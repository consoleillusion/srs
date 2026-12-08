//! `srs`: the SRS server as one program. `srs init <schema…>` and `srs serve`.

mod accounts;
mod ajv;
mod api;
mod app;
mod channels;
mod commands;
mod db;
mod error;
mod http;
mod keys;
mod limits;
mod opaque;
mod server;
mod system;
mod types_file;
mod util;
mod validate;

const USAGE: &str = "srs: JSON Schema in, JSON:API server out

  srs init <schema…> [--dir .srs]
      Generate the database migrations for the schema folder(s) or file(s)
      into --dir, and print the settings to add to .env. Run it again after
      every schema change. An existing OPAQUE_SERVER_SETUP is never replaced.

  srs serve [--dir .srs] [--port 5734]
      Apply the migrations and start the server.
";

/// Load `.env` from the working folder without replacing settings already made.
fn load_env_file() {
    let Ok(text) = std::fs::read_to_string(".env") else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let mut value = value.trim();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = &value[1..value.len() - 1];
        } else if let Some(at) = value.find(" #") {
            value = value[..at].trim_end();
        }
        if std::env::var_os(name).is_none() {
            // SAFETY: called before any other thread starts.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

struct Args {
    positionals: Vec<String>,
    dir: Option<String>,
    port: Option<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        positionals: vec![],
        dir: None,
        port: None,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let mut take = |name: &str| -> Result<String, String> {
            if let Some(value) = arg.strip_prefix(&format!("--{name}=")) {
                return Ok(value.to_owned());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("Option '--{name} <value>' argument missing"))
        };
        if arg == "--dir" || arg.starts_with("--dir=") {
            out.dir = Some(take("dir")?);
        } else if arg == "--port" || arg.starts_with("--port=") {
            out.port = Some(take("port")?);
        } else if arg.starts_with("--") {
            return Err(format!("Unknown option '{arg}'"));
        } else {
            out.positionals.push(arg.clone());
        }
        i += 1;
    }
    Ok(out)
}

fn main() {
    load_env_file();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().cloned() else {
        print!("{USAGE}");
        return;
    };
    let rest = &args[1..];
    let result = match command.as_str() {
        "init" => parse(rest).and_then(|a| commands::init(&a.positionals, a.dir.as_deref())),
        "serve" => parse(rest).and_then(|a| {
            let port = match a.port {
                Some(p) => Some(
                    p.parse::<u16>()
                        .map_err(|_| format!("--port must be a port number, got \"{p}\""))?,
                ),
                None => None,
            };
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(commands::serve(a.dir.as_deref(), port))
        }),
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        other => Err(format!("Unknown command \"{other}\".\n\n{USAGE}")),
    };
    if let Err(message) = result {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
