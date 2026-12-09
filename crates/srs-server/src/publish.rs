//! `publish`: build a site's database in a local file, with its owner
//! registered and its rows in, and upload it to Turso Cloud as a new
//! database, as `src/publish.ts`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{json, Value as Json};

use crate::app::{handle, App};
use crate::db::Db;
use crate::http::{Req, WindowLimiter};

/// What to publish.
pub struct Options {
    pub database: String,
    pub owner: String,
    pub password: String,
    pub from: Option<String>,
    pub data: Option<String>,
    pub dir: PathBuf,
    pub file: Option<String>,
    pub upload: bool,
    pub wait_seconds: u64,
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

async fn turso(args: &[&str], cwd: Option<&Path>) -> Ran {
    let command = std::env::var("SRS_TURSO_CLI").unwrap_or_else(|_| "turso".into());
    let mut parts = command.split(' ').filter(|x| !x.is_empty());
    let program = parts.next().unwrap_or("turso").to_owned();
    let mut child = tokio::process::Command::new(program);
    child
        .args(parts)
        .args(args)
        .stdin(std::process::Stdio::null());
    if let Some(cwd) = cwd {
        child.current_dir(cwd);
    }
    match child.output().await {
        Ok(output) => Ran {
            code: output.status.code().unwrap_or(1),
            out: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            err: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        },
        Err(error) => Ran {
            code: 127,
            out: String::new(),
            err: error.to_string(),
        },
    }
}

async fn shell_number(database: &str, sql: &str) -> Option<f64> {
    let ran = turso(&["db", "shell", database, sql], None).await;
    if ran.code != 0 {
        return None;
    }
    let numbers: Vec<f64> = ran
        .out
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter_map(|x| {
            let trimmed = x.trim_start_matches('-');
            (!trimmed.is_empty())
                .then(|| x.parse::<f64>().ok())
                .flatten()
        })
        .collect();
    numbers.last().copied()
}

fn total_rows_sql(tables: &[String]) -> String {
    let parts: Vec<String> = tables
        .iter()
        .map(|t| format!("(SELECT count(*) FROM {})", quote(t)))
        .collect();
    format!(
        "SELECT {} AS n",
        if parts.is_empty() {
            "0".to_owned()
        } else {
            parts.join(" + ")
        }
    )
}

/// A request to the server in this process, as the bearer client sends it.
async fn call(
    app: &Arc<App>,
    method: &str,
    path: &str,
    body: Option<&Json>,
    session: Option<&str>,
) -> (u16, Json) {
    let mut headers = vec![("accept".to_owned(), "application/vnd.api+json".to_owned())];
    if body.is_some() {
        headers.push((
            "content-type".into(),
            if path.starts_with("/key") {
                "application/json"
            } else {
                "application/vnd.api+json"
            }
            .into(),
        ));
    }
    if let Some(session) = session {
        headers.push(("authorization".into(), format!("Bearer {session}")));
    }
    let req = Req {
        method: method.into(),
        path: path.into(),
        query: String::new(),
        headers,
        body: body
            .map(|b| srs_schema::js::stringify(b).into_bytes())
            .unwrap_or_default(),
        peer: "127.0.0.1".into(),
        origin: "http://publish.internal".into(),
        inner: None,
        local: None,
    };
    let resp = handle(app, req).await;
    (
        resp.status,
        serde_json::from_slice(&resp.body).unwrap_or(Json::Null),
    )
}

fn refused(status: u16, document: &Json) -> String {
    document["errors"][0]["detail"]
        .as_str()
        .map_or_else(|| format!("status {status}"), str::to_owned)
}

/// Register the owner and log in, as `client.register` does; the session id.
async fn register(
    app: &Arc<App>,
    username: &str,
    password: &str,
) -> Result<(String, String), String> {
    let seed = crate::util::random::<32>();
    let public = srs_protocol::accounts::ed25519_public_key(&seed).map_err(|e| e.to_string())?;
    let jwk = json!({ "kty": "OKP", "crv": "Ed25519", "x": crate::util::b64(&public) });
    let (state, request) = crate::opaque::client_start_registration(password)?;
    let (status, started) = call(
        app,
        "POST",
        "/key",
        Some(&json!({ "type": "opaque_registration", "username": username, "registrationRequest": request, "clientPublicKey": jwk })),
        None,
    )
    .await;
    if status != 201 {
        return Err(refused(status, &started));
    }
    let record = crate::opaque::client_finish_registration(
        state,
        password,
        started["registrationResponse"].as_str().unwrap_or_default(),
    )?;
    let id = started["id"].as_str().unwrap_or_default().to_owned();
    let (status, finished) = call(
        app,
        "PATCH",
        &format!("/key/{id}"),
        Some(&json!({ "registrationRecord": record })),
        None,
    )
    .await;
    if status != 200 {
        return Err(refused(status, &finished));
    }
    let user_id = finished["userId"].as_str().unwrap_or_default().to_owned();

    let (state, request) = crate::opaque::client_start_login(password)?;
    let (status, started) =
        call(app, "POST", "/key", Some(&json!({ "type": "opaque_login_state", "username": username, "startLoginRequest": request, "clientPublicKey": jwk })), None).await;
    if status != 201 {
        return Err(refused(status, &started));
    }
    let finish = crate::opaque::client_finish_login(
        state,
        password,
        started["loginResponse"].as_str().unwrap_or_default(),
    )?
    .ok_or("Invalid username or password")?;
    let id = started["id"].as_str().unwrap_or_default().to_owned();
    let (status, session) = call(
        app,
        "PATCH",
        &format!("/key/{id}"),
        Some(&json!({ "finishLoginRequest": finish })),
        None,
    )
    .await;
    if status != 200 {
        return Err(refused(status, &session));
    }
    Ok((
        user_id,
        session["sessionId"].as_str().unwrap_or_default().to_owned(),
    ))
}

fn is_database_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.len() <= 63
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Build the database, then upload it unless told not to; the counts, and the URL and token when uploaded.
pub async fn publish(
    options: Options,
    loaded: &[srs_schema::types::LoadedSchema],
) -> Result<(PathBuf, IndexMap<String, u64>, Option<(String, String)>), String> {
    if !is_database_name(&options.database) {
        return Err(format!(
            "\"{}\" is not a Turso database name: lower-case letters, digits and dashes.",
            options.database
        ));
    }
    if options.from.is_some() == options.data.is_some() {
        return Err(
            "Give publish one source: --from <file.db> or --data <folder of JSON:API documents>."
                .into(),
        );
    }
    if std::env::var("OPAQUE_SERVER_SETUP").map_or(true, |x| x.is_empty()) {
        return Err("OPAQUE_SERVER_SETUP is not set. Use the value the deployed site has, or the owner cannot log in there.".into());
    }
    if options.password.chars().count() < 8 {
        return Err("The owner password must be at least 8 characters.".into());
    }
    if options.upload {
        if turso(&["db", "list"], None).await.code != 0 {
            return Err("The Turso CLI is not installed or not logged in. Install it (https://docs.turso.tech/cli/installation) and run `turso auth login`.".into());
        }
        if turso(&["db", "show", &options.database], None).await.code == 0 {
            let tables = shell_number(&options.database, "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").await;
            if tables.is_none_or(|n| n > 0.0) {
                return Err(format!(
                    "The Turso database \"{}\" already exists and is not empty, so it was not replaced. Choose another name.",
                    options.database
                ));
            }
        }
    }
    let file = crate::commands::absolute(
        &options
            .file
            .clone()
            .unwrap_or_else(|| format!("{}.db", options.database)),
    );
    if file.exists() {
        return Err(format!(
            "{} already exists. Remove it, or give another --file.",
            file.display()
        ));
    }
    let path = file.display().to_string();
    let remove_file = || {
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(format!("{path}-wal"));
    };
    let db = Db::embedded(&path).await.map_err(|e| e.message)?;
    let mut rows: IndexMap<String, u64> = IndexMap::new();
    let built = srs_schema::build::build_schema(loaded)?;
    let result = async {
        crate::commands::apply_migrations(&db, &options.dir.join("migrations")).await?;
        let mut app = crate::commands::create_app(loaded, db.clone(), None, Some("bearer")).await?;
        app.rate = WindowLimiter::new(0);
        app.http.log = false;
        let app = Arc::new(app);
        let (user_id, session) = register(&app, &options.owner, &options.password).await?;
        if let Some(from) = &options.from {
            let from = crate::commands::absolute(from).display().to_string();
            let plan = crate::import::plan_import(&from).await?;
            rows = crate::import::copy_rows(&from, &plan, &db, &built.ordered_tables, &user_id)
                .await?;
        } else {
            let folder = crate::commands::absolute(options.data.as_deref().unwrap_or_default());
            let mut files: Vec<String> = std::fs::read_dir(&folder)
                .map_err(|e| format!("{}: {e}", folder.display()))?
                .filter_map(|x| x.ok())
                .map(|x| x.file_name().to_string_lossy().into_owned())
                .filter(|x| x.ends_with(".json"))
                .collect();
            files.sort();
            if files.is_empty() {
                return Err(format!("{} holds no .json files.", folder.display()));
            }
            for name in files {
                let text = std::fs::read_to_string(folder.join(&name))
                    .map_err(|e| format!("{name}: {e}"))?;
                let document: Json =
                    serde_json::from_str(&text).map_err(|e| format!("{name}: {e}"))?;
                let resources = match &document["data"] {
                    Json::Array(items) => items.clone(),
                    other => vec![other.clone()],
                };
                for resource in resources {
                    let kind = resource["type"].as_str().unwrap_or_default().to_owned();
                    let (status, answer) = call(
                        &app,
                        "POST",
                        &format!("/{kind}"),
                        Some(&json!({ "data": resource })),
                        Some(&session),
                    )
                    .await;
                    if status >= 300 {
                        return Err(format!(
                            "{name}: {kind} {} was refused: {}",
                            resource["id"].as_str().unwrap_or_default(),
                            refused(status, &answer)
                        ));
                    }
                    *rows.entry(kind).or_default() += 1;
                }
            }
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(error) = result {
        db.close().await;
        remove_file();
        return Err(error);
    }

    let user_tables: Vec<String> = built
        .ordered_tables
        .iter()
        .map(|x| x.table_name.clone())
        .collect();
    let checked = async {
        let integrity = db.query("PRAGMA integrity_check", vec![]).await.map_err(|e| e.message)?;
        if !matches!(integrity.rows.first().and_then(|r| r.first()), Some(srs_store::Value::Text(t)) if t == "ok") {
            return Err(format!("{} failed its integrity check", file.display()));
        }
        let broken = db.query("PRAGMA foreign_key_check", vec![]).await.map_err(|e| e.message)?;
        if !broken.rows.is_empty() {
            return Err(format!("{} has {} rows whose foreign key finds no row.", file.display(), broken.rows.len()));
        }
        db.exec("PRAGMA journal_mode = WAL").await.map_err(|e| e.message)?;
        db.exec("PRAGMA wal_checkpoint(TRUNCATE)").await.map_err(|e| e.message)?;
        let total = db.get(&total_rows_sql(&user_tables), vec![]).await.map_err(|e| e.message)?.and_then(|row| crate::db::number(&row, "n")).unwrap_or(0.0);
        Ok(total)
    }
    .await;
    db.close().await;
    let total = checked?;
    let _ = std::fs::remove_file(format!("{path}-wal"));

    let summary = if rows.is_empty() {
        "no rows".to_owned()
    } else {
        rows.iter()
            .map(|(t, n)| format!("{n} {t}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "Built {}: {summary}, owned by {}.",
        file.display(),
        options.owner
    );
    if !options.upload {
        return Ok((file, rows, None));
    }

    let staging = std::env::temp_dir().join(format!("srs-publish-{}", crate::util::random_uuid()));
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let uploaded = async {
        let named = staging.join(format!("{}.db", options.database));
        std::fs::copy(&file, &named).map_err(|e| e.to_string())?;
        let named_text = named.display().to_string();
        let mut attempt = 1;
        loop {
            println!("Uploading to Turso as \"{}\"{}...", options.database, if attempt > 1 { format!(" (attempt {attempt})") } else { String::new() });
            let imported = turso(&["db", "import", &named_text], Some(&staging)).await;
            let found = if imported.code == 0 { shell_number(&options.database, &total_rows_sql(&user_tables)).await } else { None };
            if found == Some(total) {
                break;
            }
            let why = if imported.code != 0 {
                if imported.err.is_empty() { imported.out.clone() } else { imported.err.clone() }
            } else {
                format!("it holds {} rows, not {}", found.map_or_else(|| "no".to_owned(), |n| n.to_string()), total)
            };
            if attempt >= 3 {
                return Err(format!("The upload failed three times; the last time: {why}"));
            }
            println!("The upload did not complete: {why}.");
            if turso(&["db", "show", &options.database], None).await.code == 0 {
                if let Some(n) = found.filter(|n| *n > 0.0) {
                    return Err(format!(
                        "\"{}\" now holds {n} rows, not {total}; check it with `turso db shell {}`.",
                        options.database, options.database
                    ));
                }
                turso(&["db", "destroy", &options.database, "--yes"], None).await;
            }
            tokio::time::sleep(Duration::from_secs(options.wait_seconds)).await;
            attempt += 1;
        }
        Ok(())
    }
    .await;
    let _ = std::fs::remove_dir_all(&staging);
    uploaded?;

    let url = turso(&["db", "show", &options.database, "--url"], None).await;
    let token = turso(&["db", "tokens", "create", &options.database], None).await;
    if url.code != 0 || token.code != 0 {
        return Err(format!(
            "Uploaded, but reading the URL or making a token failed: {}. Run `turso db show {db} --url` and `turso db tokens create {db}`.",
            if url.err.is_empty() { token.err } else { url.err },
            db = options.database
        ));
    }
    Ok((file, rows, Some((url.out, token.out))))
}
