//! `init` and `serve`, as `src/commands.ts`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use srs_schema::migration::{database_objects, plan_migration, state_of, ObjectState};
use srs_schema::types::LoadedSchema;

use crate::app::{App, DEFAULT_HANDSHAKES_PER_MINUTE};
use crate::db::{Db, RemoteSettings};
use crate::http::{HttpOptions, WindowLimiter};
use crate::keys::{create_server_keys, parse_server_keys, parse_transition};

/// Where `init` writes unless told otherwise.
pub const DEFAULT_DIR: &str = ".srs";
/// The separator between statements in a migration file.
pub const BREAKPOINT: &str = "--> statement-breakpoint";

type Result<T> = std::result::Result<T, String>;

/// `.srs/config.json`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectConfig {
    version: u32,
    schemas: Vec<String>,
    schema_hash: String,
}

fn invocation() -> &'static str {
    "srs"
}

/// `schemaHash`: SHA-256 of the import paths and schemas, as JSON.
pub fn schema_hash(loaded: &[LoadedSchema]) -> String {
    let content: Vec<Value> = loaded
        .iter()
        .map(|x| json!([x.import_path, Value::Object(x.schema.clone())]))
        .collect();
    crate::util::hex(&Sha256::digest(
        srs_schema::js::stringify(&Value::Array(content)).as_bytes(),
    ))
}

fn load(schemas: &[String]) -> Result<Vec<LoadedSchema>> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let targets: Vec<PathBuf> = schemas.iter().map(|x| cwd.join(x)).collect();
    srs_schema::load::load_schemas_embedded(&crate::system::SYSTEM_SCHEMAS, &targets, &cwd)
}

/// Write a file when its content changed.
fn write_if_changed(path: &Path, content: &str) -> Result<bool> {
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

fn relative(path: &Path) -> String {
    let cwd = std::env::current_dir().unwrap_or_default();
    match path.strip_prefix(&cwd) {
        Ok(rest) if rest.as_os_str().is_empty() => ".".into(),
        Ok(rest) => rest.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

fn absolute(path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    let joined = if path.is_absolute() {
        path
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The migration stamp: the time as `YYYYMMDDHHMMSSmmm`.
fn stamp() -> String {
    crate::util::iso(crate::util::now())
        .chars()
        .filter(char::is_ascii_digit)
        .take(17)
        .collect()
}

/// `generateMigrations`.
fn generate_migrations(
    dir: &Path,
    loaded: &[LoadedSchema],
) -> Result<srs_schema::types::BuiltSchema> {
    let built = srs_schema::build::build_schema(loaded)?;
    let state_path = dir.join("schema-state.json");
    let recorded: ObjectState = fs::read_to_string(&state_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let wanted = database_objects(&built);
    let statements: Vec<String> = plan_migration(&wanted, &recorded)?
        .into_iter()
        .map(|x| x.trim_end().trim_end_matches(';').trim_end().to_owned())
        .collect();
    if statements.is_empty() {
        println!("No schema changes.");
        return Ok(built);
    }
    let existing = fs::read_dir(dir).map(|x| x.count()).unwrap_or(0);
    let name = format!(
        "{}_{}",
        stamp(),
        if existing == 0 { "initial" } else { "auto" }
    );
    let folder = dir.join(&name);
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    fs::write(
        folder.join("migration.sql"),
        statements.join(&format!(";\n{BREAKPOINT}\n")) + ";\n",
    )
    .map_err(|e| e.to_string())?;
    let state = serde_json::to_string_pretty(&state_of(&wanted)).map_err(|e| e.to_string())?;
    fs::write(&state_path, state + "\n").map_err(|e| e.to_string())?;
    println!("Migration {name}: {} statement(s).", statements.len());
    Ok(built)
}

/// `init`.
pub fn init(schemas: &[String], dir: Option<&str>) -> Result<()> {
    let dir = absolute(dir.unwrap_or(DEFAULT_DIR));
    if schemas.is_empty() {
        return Err(format!(
            "Give init a schema folder or files, e.g. `{} init schemas`.",
            invocation()
        ));
    }
    let loaded = load(schemas)?;
    let built = generate_migrations(&dir.join("migrations"), &loaded)?;
    let config = ProjectConfig {
        version: 1,
        schemas: schemas.iter().map(|x| relative(&absolute(x))).collect(),
        schema_hash: schema_hash(&loaded),
    };
    write_if_changed(
        &dir.join("config.json"),
        &(serde_json::to_string_pretty(&config).unwrap() + "\n"),
    )?;
    let registry = srs_query::registry::build_registry(&built)?;
    write_if_changed(
        &dir.join("types.ts"),
        &crate::types_file::generate_types(&registry),
    )?;
    let loaded_json = serde_json::to_value(&loaded).map_err(|e| e.to_string())?;
    write_if_changed(
        &dir.join("schemas.json"),
        &(srs_schema::js::stringify(&loaded_json) + "\n"),
    )?;

    println!(
        "\nInitialised {} ({} tables).",
        relative(&dir),
        built.ordered_tables.len()
    );
    match std::env::var("OPAQUE_SERVER_SETUP").ok().filter(|x| !x.is_empty()) {
        Some(_) => println!("\nOPAQUE_SERVER_SETUP is already set, so it was kept."),
        None => println!(
            "\nAdd this to your .env (keep it secret; changing it locks every user out):\n\n  OPAQUE_SERVER_SETUP={}\n",
            crate::opaque::create_setup()
        ),
    }
    match std::env::var("SRS_SERVER_KEYS")
        .ok()
        .filter(|x| !x.is_empty())
    {
        Some(setting) => println!(
            "\nSRS_SERVER_KEYS is already set, so it was kept. Clients pin:\n\n  {}\n",
            parse_server_keys(&setting)?.fingerprint
        ),
        None => {
            let (keys, setting) = create_server_keys();
            println!(
                "\nAdd this to your .env too (keep it secret; changing it breaks every pinned client):\n\n  SRS_SERVER_KEYS={setting}\n\nGive clients this fingerprint to pin:\n\n  {}\n",
                keys.fingerprint
            );
        }
    }
    println!("Optional .env settings: DB_PATH (default .db), PORT (default 5734), SRS_ADMINS (comma-separated usernames).");
    println!(
        "\nThen run `{} serve`. Run init again after any schema change.",
        invocation()
    );
    Ok(())
}

fn read_config(dir: &Path) -> Result<ProjectConfig> {
    let path = dir.join("config.json");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "No {}. Run `{} init <schema…>` first, in {}.",
                path.display(),
                invocation(),
                std::env::current_dir().unwrap_or_default().display()
            ))
        }
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `applyMigrations`.
pub async fn apply_migrations(db: &Db, folder: &Path) -> Result<()> {
    let fail = |e: srs_store::StoreError| e.message;
    db.exec("CREATE TABLE IF NOT EXISTS `__migrations` (`name` text PRIMARY KEY, `applied_at` integer NOT NULL)").await.map_err(fail)?;
    let applied: Vec<String> = db
        .all("SELECT name FROM `__migrations`", vec![])
        .await
        .map_err(fail)?
        .iter()
        .filter_map(|row| crate::db::text(row, "name"))
        .collect();
    let mut names: Vec<String> = fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .filter_map(|x| x.ok())
        .filter(|x| x.file_type().is_ok_and(|t| t.is_dir()))
        .map(|x| x.file_name().to_string_lossy().into_owned())
        .filter(|x| !applied.contains(x))
        .collect();
    names.sort();
    db.exec("PRAGMA foreign_keys = OFF").await.map_err(fail)?;
    let result = async {
        for name in names {
            let sql = fs::read_to_string(folder.join(&name).join("migration.sql"))
                .map_err(|e| e.to_string())?;
            let tx = db.begin().await.map_err(fail)?;
            let step = async {
                for statement in sql.split(BREAKPOINT) {
                    if !statement.trim().is_empty() {
                        tx.exec(statement).await.map_err(fail)?;
                    }
                }
                tx.run(
                    "INSERT INTO `__migrations` (`name`, `applied_at`) VALUES (?, ?)",
                    vec![
                        srs_store::Value::Text(name.clone()),
                        srs_store::Value::Integer(crate::util::now()),
                    ],
                )
                .await
                .map_err(fail)?;
                Ok::<(), String>(())
            }
            .await;
            match step {
                Ok(()) => tx.commit().await.map_err(fail)?,
                Err(e) => {
                    tx.rollback().await;
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    .await;
    db.exec("PRAGMA foreign_keys = ON").await.map_err(fail)?;
    result
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn list(value: Option<String>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect()
}

/// `remoteSettings`.
fn remote_settings() -> Result<Option<RemoteSettings>> {
    let Some(url) = env("SRS_DATABASE_URL").filter(|x| !x.is_empty()) else {
        return Ok(None);
    };
    if !["libsql://", "http://", "https://", "turso://"]
        .iter()
        .any(|p| url.starts_with(p))
    {
        return Err(format!(
            "SRS_DATABASE_URL must be a Turso URL (libsql://…), got \"{url}\""
        ));
    }
    Ok(Some(RemoteSettings {
        url,
        token: env("SRS_DATABASE_TOKEN"),
    }))
}

/// Build the server's state, as `createServerApp`.
pub async fn create_app(loaded: &[LoadedSchema], db: Db, migrations: Option<&Path>) -> Result<App> {
    let transport = env("SRS_TRANSPORT").unwrap_or_else(|| "noise".into());
    if transport == "bearer" {
        return Err("The Rust server serves only the Noise transport; SRS_TRANSPORT=bearer needs the TypeScript server.".into());
    }
    if transport != "noise" {
        return Err(format!(
            "SRS_TRANSPORT must be \"noise\" or \"bearer\", got \"{transport}\""
        ));
    }
    let server_keys = env("SRS_SERVER_KEYS").filter(|x| !x.is_empty()).ok_or_else(|| {
        format!(
            "SRS_SERVER_KEYS is required for the Noise transport; run the init command (`{} init <schemas>`) to create it.",
            invocation()
        )
    })?;
    let setup = env("OPAQUE_SERVER_SETUP")
        .filter(|x| !x.is_empty())
        .ok_or_else(|| format!("OPAQUE_SERVER_SETUP is required; run the init command (`{} init <schemas>`) to create it.", invocation()))?;
    let server_keys = parse_server_keys(&server_keys)?;
    let previous = env("SRS_PREVIOUS_SERVER_KEYS");
    let transition = env("SRS_KEY_TRANSITION");
    if previous.is_some() != transition.is_some() {
        return Err("SRS_PREVIOUS_SERVER_KEYS and SRS_KEY_TRANSITION are set together, by the rotate-keys command".into());
    }
    let rotation = match (previous, transition) {
        (Some(previous), Some(transition)) => {
            let previous = parse_server_keys(&previous)?;
            let transition = parse_transition(&transition)?;
            srs_protocol::server_keys::check_transition(
                &previous.public,
                &server_keys.public,
                transition.stop_at,
                &transition.signature,
            )
            .map_err(|e| e.to_string())?;
            Some((previous, transition))
        }
        _ => None,
    };
    if env("MIGRATE_ON_START").as_deref() != Some("false") {
        if let Some(folder) = migrations {
            apply_migrations(&db, folder).await?;
        }
    }
    let built = srs_schema::build::build_schema(loaded)?;
    let registry = srs_query::registry::build_registry(&built)?;
    let http = HttpOptions::from_env()?;
    let audit = registry.get("audit_log").is_some();
    Ok(App {
        db,
        built,
        audit,
        registry,
        opaque: crate::opaque::parse_setup(&setup)?,
        server_keys,
        rotation,
        channels: Default::default(),
        rate: WindowLimiter::new(http.rate_limit_per_minute),
        handshakes: WindowLimiter::new(DEFAULT_HANDSHAKES_PER_MINUTE),
        http,
        admins: list(env("SRS_ADMINS"))
            .into_iter()
            .map(|x| x.to_lowercase())
            .collect(),
        retain_reads: env("SRS_RETAIN_READS").as_deref() == Some("true"),
        allow_reset: env("SRS_ALLOW_RESET").as_deref() != Some("false"),
        base: String::new(),
    })
}

/// `serve`.
pub async fn serve(dir: Option<&str>, port: Option<u16>) -> Result<()> {
    let dir = absolute(dir.unwrap_or(DEFAULT_DIR));
    let config = read_config(&dir)?;
    let loaded = load(&config.schemas)?;
    if schema_hash(&loaded) != config.schema_hash {
        return Err(format!(
            "The schemas changed since init. Run `{} init {}` again, then serve.",
            invocation(),
            config.schemas.join(" ")
        ));
    }
    let db = match remote_settings()? {
        Some(settings) => Db::remote(settings),
        None => Db::embedded(&env("DB_PATH").unwrap_or_else(|| ".db".into()))
            .await
            .map_err(|e| e.message)?,
    };
    let migrations = dir.join("migrations");
    let app = Arc::new(create_app(&loaded, db, Some(&migrations)).await?);
    let port = match port {
        Some(port) => port,
        None => env("PORT").map_or(Ok(5734), |p| {
            p.parse()
                .map_err(|_| format!("PORT must be a port number, got \"{p}\""))
        })?,
    };
    crate::server::run(app, port).await
}
