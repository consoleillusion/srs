//! `srs`: the SRS server as one program. `srs init <schema…>` and `srs serve`.

mod accounts;
mod ajv;
mod api;
mod app;
mod backup;
mod bearer;
mod channels;
mod commands;
mod db;
mod error;
mod http;
mod import;
mod keys;
mod limits;
mod metrics;
mod opaque;
mod server;
mod system;
mod types_file;
mod util;
mod validate;
mod verify;
mod yaml;

const USAGE: &str = "srs: JSON Schema in, JSON:API server out

  srs init <schema…> [--dir .srs]
      Generate the database migrations for the schema folder(s) or file(s)
      into --dir, and print the settings to add to .env. Run it again after
      every schema change. An existing OPAQUE_SERVER_SETUP is never replaced.

  srs serve [--dir .srs] [--port 5734]
      Apply the migrations and start the server. Set SRS_BACKUP_DIR to take
      scheduled backups while it runs.

  srs migrate [--dir .srs]
      Apply the migrations to the database without serving: the embedded file,
      or the remote one when SRS_DATABASE_URL is set.

  srs backup <file>
      Write a verified copy of the database (DB_PATH). Needs the server stopped.

  srs restore <file> [--force]
      Replace the database (DB_PATH) with a verified backup. Needs the server stopped.

  srs rotate-keys [--days 30]
      Create a new server key bundle and a transition statement signed by the
      current one (SRS_SERVER_KEYS). Pinned clients follow it for --days days.

  srs import <file.db> [--out schemas] [--force]
      Read an existing SQLite database and write one schema per table, keeping
      its keys and foreign keys, and import-report.md. The file is only read.

  srs import <file.db> --data --owner <username> [--dir .srs]
      Copy the rows into the database built from those schemas (after init and
      registering the owner). The server must be stopped.

  srs health
      Exit 0 when the server on PORT (default 5734) answers /readyz, as a
      container health check.

  srs verify-signatures
      Check every retained request signature against its certificate and the
      user's identity key, from the database alone. Needs the server stopped.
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
    days: Option<String>,
    force: bool,
    out: Option<String>,
    owner: Option<String>,
    data: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        positionals: vec![],
        dir: None,
        port: None,
        days: None,
        force: false,
        out: None,
        owner: None,
        data: false,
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
        } else if arg == "--days" || arg.starts_with("--days=") {
            out.days = Some(take("days")?);
        } else if arg == "--force" {
            out.force = true;
        } else if arg == "--data" {
            out.data = true;
        } else if arg == "--out" || arg.starts_with("--out=") {
            out.out = Some(take("out")?);
        } else if arg == "--owner" || arg.starts_with("--owner=") {
            out.owner = Some(take("owner")?);
        } else if arg.starts_with("--") {
            return Err(format!("Unknown option '{arg}'"));
        } else {
            out.positionals.push(arg.clone());
        }
        i += 1;
    }
    Ok(out)
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

fn run(command: &str, rest: &[String]) -> Result<(), String> {
    let args = parse(rest)?;
    match command {
        "init" => commands::init(&args.positionals, args.dir.as_deref()),
        "serve" => {
            let port = match &args.port {
                Some(p) => Some(
                    p.parse::<u16>()
                        .map_err(|_| format!("--port must be a port number, got \"{p}\""))?,
                ),
                None => None,
            };
            runtime()?.block_on(commands::serve(args.dir.as_deref(), port))
        }
        "migrate" => runtime()?.block_on(commands::migrate(args.dir.as_deref())),
        "backup" => match args.positionals.first() {
            Some(file) => runtime()?.block_on(commands::backup(file)),
            None => Err("Give backup a file to write, e.g. `srs backup backups/srs.db`.".into()),
        },
        "restore" => match args.positionals.first() {
            Some(file) => runtime()?.block_on(commands::restore(file, args.force)),
            None => Err("Give restore a backup file, e.g. `srs restore backups/srs.db`.".into()),
        },
        "rotate-keys" => {
            let days = match &args.days {
                Some(d) => d
                    .parse::<f64>()
                    .map_err(|_| "--days must be at least 1".to_owned())?,
                None => 30.0,
            };
            commands::rotate_keys(days)
        }
        "import" => {
            let Some(file) = args.positionals.first() else {
                return Err(
                    "Give import an SQLite database file, e.g. `srs import shop.db`.".into(),
                );
            };
            if args.data {
                let owner = args.owner.as_deref().ok_or("import --data needs --owner <username>: the registered user who will own the rows")?;
                runtime()?.block_on(commands::import_data(file, owner, args.dir.as_deref()))
            } else {
                runtime()?.block_on(commands::import_schemas(
                    file,
                    args.out.as_deref().unwrap_or("schemas"),
                    args.force,
                ))
            }
        }
        "health" => commands::health(),
        "verify-signatures" => runtime()?.block_on(commands::verify_signatures()),
        other => Err(format!("Unknown command \"{other}\".\n\n{USAGE}")),
    }
}

fn main() {
    load_env_file();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().cloned() else {
        print!("{USAGE}");
        return;
    };
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        print!("{USAGE}");
        return;
    }
    if let Err(message) = run(&command, &args[1..]) {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
