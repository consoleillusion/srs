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

pub fn absolute(path: &str) -> PathBuf {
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
    let cwd = std::env::current_dir().unwrap_or_default();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && env("SRS_IN_CONTAINER").as_deref() == Some("1") => {
            let mounted = fs::read_dir(&cwd).map(|mut x| x.next().is_some()).unwrap_or(false);
            return Err(if mounted {
                format!("The folder mounted at {} has no {}. Run init in that folder on the host first.", cwd.display(), relative(&path))
            } else {
                format!(
                    "Nothing is mounted at {}. From the folder where you ran init, run:\n\n  podman run -p 5734:5734 --userns=keep-id -v \"$PWD\":/project:ro,z -v srs-data:/data srs\n",
                    cwd.display()
                )
            });
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("No {}. Run `{} init <schema…>` first, in {}.", path.display(), invocation(), cwd.display()))
        }
        Err(e) => {
            return Err(format!(
                "Cannot read {}: {e}. If the project is mounted into a container, check that the container user can read it (with Podman: add :z to the mount on SELinux systems, and run rootless with --userns=keep-id).",
                path.display()
            ))
        }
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
pub async fn create_app(
    loaded: &[LoadedSchema],
    db: Db,
    migrations: Option<&Path>,
    transport: Option<&str>,
) -> Result<App> {
    let transport = transport
        .map(str::to_owned)
        .or_else(|| env("SRS_TRANSPORT"))
        .unwrap_or_else(|| "noise".into());
    if transport != "noise" && transport != "bearer" {
        return Err(format!(
            "SRS_TRANSPORT must be \"noise\" or \"bearer\", got \"{transport}\""
        ));
    }
    let keys_setting = env("SRS_SERVER_KEYS").filter(|x| !x.is_empty());
    if transport == "noise" && keys_setting.is_none() {
        return Err(format!(
            "SRS_SERVER_KEYS is required for the Noise transport; run the init command (`{} init <schemas>`) to create it, or set SRS_TRANSPORT=bearer to serve over TLS instead.",
            invocation()
        ));
    }
    let setup = env("OPAQUE_SERVER_SETUP")
        .filter(|x| !x.is_empty())
        .ok_or_else(|| format!("OPAQUE_SERVER_SETUP is required; run the init command (`{} init <schemas>`) to create it.", invocation()))?;
    let server_keys = keys_setting.as_deref().map(parse_server_keys).transpose()?;
    let previous = env("SRS_PREVIOUS_SERVER_KEYS");
    let transition = env("SRS_KEY_TRANSITION");
    if previous.is_some() != transition.is_some() {
        return Err("SRS_PREVIOUS_SERVER_KEYS and SRS_KEY_TRANSITION are set together, by the rotate-keys command".into());
    }
    let rotation = match (previous, transition, &server_keys) {
        (Some(previous), Some(transition), Some(server_keys)) => {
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
        bearer: transport == "bearer",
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
        metrics: None,
    })
}

fn check_schemas(dir: &Path) -> Result<ProjectConfig> {
    let config = read_config(dir)?;
    let loaded = load(&config.schemas)?;
    if schema_hash(&loaded) != config.schema_hash {
        return Err(format!(
            "The schemas changed since init. Run `{} init {}` again first.",
            invocation(),
            config.schemas.join(" ")
        ));
    }
    Ok(config)
}

fn db_path() -> PathBuf {
    absolute(&env("DB_PATH").unwrap_or_else(|| ".db".into()))
}

/// `migrate`.
pub async fn migrate(dir: Option<&str>) -> Result<()> {
    let dir = absolute(dir.unwrap_or(DEFAULT_DIR));
    check_schemas(&dir)?;
    let remote = remote_settings()?;
    let db = match &remote {
        Some(settings) => Db::remote(settings.clone()),
        None => Db::embedded(&db_path().display().to_string())
            .await
            .map_err(|e| e.message)?,
    };
    let result = apply_migrations(&db, &dir.join("migrations")).await;
    db.close().await;
    result?;
    println!(
        "Migrations applied to {}.",
        remote.map_or_else(|| db_path().display().to_string(), |r| r.url)
    );
    Ok(())
}

/// `backup`.
pub async fn backup(file: &str) -> Result<()> {
    if remote_settings()?.is_some() {
        return Err("backup copies the embedded database file; a remote database is backed up by Turso (point-in-time recovery).".into());
    }
    let db = Db::embedded(&db_path().display().to_string())
        .await
        .map_err(|e| e.message)?;
    let result = crate::backup::backup_database(&db, Path::new(file)).await;
    db.close().await;
    result?;
    println!("Backed up to {}", absolute(file).display());
    Ok(())
}

/// `restore`.
pub async fn restore(file: &str, force: bool) -> Result<()> {
    let target = db_path();
    crate::backup::restore_database(Path::new(file), &target, force).await?;
    println!(
        "Restored {} to {}",
        absolute(file).display(),
        target.display()
    );
    Ok(())
}

/// `rotate-keys`.
pub fn rotate_keys(days: f64) -> Result<()> {
    let current = env("SRS_SERVER_KEYS")
        .filter(|x| !x.is_empty())
        .ok_or("SRS_SERVER_KEYS must be set to the bundle being replaced")?;
    if !days.is_finite() || days < 1.0 {
        return Err("--days must be at least 1".into());
    }
    let previous = parse_server_keys(&current)?;
    let (next, setting) = create_server_keys();
    let stop_at = crate::util::now() + (days * 24.0 * 60.0 * 60_000.0) as i64;
    let message = srs_protocol::server_keys::transition_message(
        &previous.public,
        &next.public,
        stop_at as u64,
    )
    .map_err(|e| e.to_string())?;
    let signature = srs_protocol::accounts::ed25519_sign(&message, &previous.ed25519_private)
        .map_err(|e| e.to_string())?;
    let mut raw = (stop_at as u64).to_be_bytes().to_vec();
    raw.extend_from_slice(&signature);
    let transition = format!(
        "{}{}",
        crate::keys::TRANSITION_PREFIX,
        crate::util::b64(&raw)
    );
    println!(
        "Set these three settings (keep them secret), then restart:\n\n  SRS_SERVER_KEYS={setting}\n  SRS_PREVIOUS_SERVER_KEYS={current}\n  SRS_KEY_TRANSITION={transition}\n\nClients pinned to {} move to {} on their own until {}. After that, remove SRS_PREVIOUS_SERVER_KEYS and SRS_KEY_TRANSITION; clients that have not moved must be given the new fingerprint by hand.",
        previous.fingerprint,
        next.fingerprint,
        crate::util::iso(stop_at)
    );
    Ok(())
}

/// `import <file>`: one schema per table, and the report.
pub async fn import_schemas(file: &str, out: &str, force: bool) -> Result<()> {
    let source = absolute(file);
    let plan = crate::import::plan_import(&source.display().to_string()).await?;
    let out = absolute(out);
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for table in &plan.tables {
        let path = out.join(format!("{}.yaml", table.target));
        if !force && path.exists() {
            return Err(format!(
                "{} exists. Use --force to replace it, or another --out folder.",
                path.display()
            ));
        }
    }
    for table in &plan.tables {
        let path = out.join(format!("{}.yaml", table.target));
        fs::write(
            &path,
            crate::yaml::stringify(&Value::Object(table.schema.clone())),
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let names: Vec<&str> = plan.tables.iter().map(|x| x.target.as_str()).collect();
    let notes = if plan.notes.is_empty() {
        "Everything was carried over.\n".to_owned()
    } else {
        plan.notes
            .iter()
            .map(|x| format!("- {x}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    };
    let report = format!(
        "# Import report\n\nSource: {}\n\n{} tables: {}\n\n{notes}",
        source.display(),
        plan.tables.len(),
        names.join(", ")
    );
    fs::write(absolute("import-report.md"), &report).map_err(|e| e.to_string())?;
    println!("{report}");
    println!(
        "Wrote {} schemas to {}, and this report to import-report.md.\nReview the schemas (add x-access rules), then:\n\n  {inv} init {}\n  {inv} serve            # register the user who will own the rows, then stop it\n  {inv} import {file} --data --owner <username>",
        plan.tables.len(),
        out.display(),
        relative(&out),
        inv = invocation()
    );
    Ok(())
}

/// `import <file> --data --owner <username>`: copy the rows in.
pub async fn import_data(file: &str, owner: &str, dir: Option<&str>) -> Result<()> {
    let dir = absolute(dir.unwrap_or(DEFAULT_DIR));
    let config = check_schemas(&dir)?;
    let loaded = load(&config.schemas)?;
    let remote = remote_settings()?;
    let db = match &remote {
        Some(settings) => Db::remote(settings.clone()),
        None => Db::embedded(&db_path().display().to_string())
            .await
            .map_err(|e| e.message)?,
    };
    let result = async {
        apply_migrations(&db, &dir.join("migrations")).await?;
        let user = db
            .get("SELECT `id` FROM `user` WHERE lower(`username`) = lower(?)", vec![srs_store::Value::Text(owner.into())])
            .await
            .map_err(|e| e.message)?
            .ok_or_else(|| format!("No user \"{owner}\". Start the server, register that user, stop the server, and run this again."))?;
        let owner_id = crate::db::blob(&user, "id").map(|b| crate::util::uuid_text(&b)).ok_or("Expected a UUID")?;
        let source = absolute(file).display().to_string();
        let plan = crate::import::plan_import(&source).await?;
        let built = srs_schema::build::build_schema(&loaded)?;
        let counts = crate::import::copy_rows(&source, &plan, &db, &built.ordered_tables, &owner_id).await?;
        for (table, count) in &counts {
            println!("{table}: {count} rows");
        }
        println!(
            "\nImported into {}, owned by {owner}.",
            remote.as_ref().map_or_else(|| db_path().display().to_string(), |r| r.url.clone())
        );
        Ok(())
    }
    .await;
    db.close().await;
    result
}

/// The `publish` command line.
pub struct PublishArgs {
    pub database: String,
    pub owner: String,
    pub password: String,
    pub from: Option<String>,
    pub data: Option<String>,
    pub dir: Option<String>,
    pub file: Option<String>,
    pub upload: bool,
}

/// `publish`.
pub async fn publish(args: PublishArgs) -> Result<()> {
    let dir = absolute(args.dir.as_deref().unwrap_or(DEFAULT_DIR));
    let config = check_schemas(&dir)?;
    let loaded = load(&config.schemas)?;
    let owner = args.owner.clone();
    let options = crate::publish::Options {
        database: args.database,
        owner: args.owner,
        password: args.password,
        from: args.from,
        data: args.data,
        dir,
        file: args.file,
        upload: args.upload,
        wait_seconds: match env("SRS_PUBLISH_WAIT_SECONDS") {
            Some(s) => s.parse().map_err(|_| {
                format!("SRS_PUBLISH_WAIT_SECONDS must be a whole number of seconds, got \"{s}\"")
            })?,
            None => 60,
        },
    };
    let (_, _, uploaded) = crate::publish::publish(options, &loaded).await?;
    if let Some((url, token)) = uploaded {
        println!(
            "\nUploaded. Set these where the site is deployed (for example Vercel, Settings, Environment Variables), then redeploy:\n\n  SRS_DATABASE_URL={url}\n  SRS_DATABASE_TOKEN={token}\n\nOPAQUE_SERVER_SETUP must stay the value this was built with. Log in as {owner}."
        );
    }
    Ok(())
}

/// `health`: whether the server on this machine answers `/readyz`.
pub fn health() -> Result<()> {
    use std::io::{Read, Write};
    use std::time::Duration;
    let port: u16 = env("PORT").and_then(|p| p.parse().ok()).unwrap_or(5734);
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|e| format!("not ready: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(
            format!("GET /readyz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .map_err(|e| format!("not ready: {e}"))?;
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    if answer.starts_with("HTTP/1.1 200") {
        Ok(())
    } else {
        Err(format!(
            "not ready: {}",
            answer.lines().next().unwrap_or("no answer")
        ))
    }
}

/// `verify-signatures`.
pub async fn verify_signatures() -> Result<()> {
    let db = Db::embedded(&db_path().display().to_string())
        .await
        .map_err(|e| e.message)?;
    let results = crate::verify::verify_retained_signatures(&db).await;
    db.close().await;
    let results = results?;
    for result in &results {
        println!(
            "{} {} {} {}{}",
            if result.valid { "ok     " } else { "INVALID" },
            result.audit_id,
            result.action,
            result.resource,
            result
                .reason
                .as_ref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default()
        );
    }
    let invalid = results.iter().filter(|x| !x.valid).count();
    println!(
        "\n{} retained signatures, {invalid} invalid.",
        results.len()
    );
    if invalid > 0 {
        std::process::exit(1);
    }
    Ok(())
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
    let remote = remote_settings()?.is_some();
    let migrations = dir.join("migrations");
    let metrics_port = match env("SRS_METRICS_PORT").filter(|x| !x.is_empty()) {
        Some(p) => Some(
            p.parse::<u16>()
                .map_err(|_| format!("SRS_METRICS_PORT must be a port number, got \"{p}\""))?,
        ),
        None => None,
    };
    let mut app = create_app(&loaded, db, Some(&migrations), None).await?;
    let metrics = metrics_port.map(|_| Arc::new(crate::metrics::Metrics::default()));
    app.metrics = metrics.clone();
    let app = Arc::new(app);
    let port = match port {
        Some(port) => port,
        None => env("PORT").map_or(Ok(5734), |p| {
            p.parse()
                .map_err(|_| format!("PORT must be a port number, got \"{p}\""))
        })?,
    };
    let metrics_server = match (&metrics, metrics_port) {
        (Some(metrics), Some(port)) => Some(crate::metrics::serve(metrics.clone(), port).await?),
        _ => None,
    };
    let backups = match env("SRS_BACKUP_DIR").filter(|x| !x.is_empty()) {
        Some(backup_dir) if !remote => {
            let invalid_hours = || {
                "SRS_BACKUP_INTERVAL_HOURS must be a number of hours of at least 1/60".to_owned()
            };
            let invalid_keep = || "SRS_BACKUP_KEEP must be a whole number of at least 1".to_owned();
            let hours: f64 = env("SRS_BACKUP_INTERVAL_HOURS")
                .map_or(Ok(24.0), |h| h.parse::<f64>().map_err(|_| invalid_hours()))?;
            let keep: f64 = env("SRS_BACKUP_KEEP")
                .map_or(Ok(7.0), |k| k.parse::<f64>().map_err(|_| invalid_keep()))?;
            if keep.fract() != 0.0 || keep < 1.0 {
                return Err(invalid_keep());
            }
            let schedule = crate::backup::Schedule {
                dir: absolute(&backup_dir),
                interval_ms: hours * 3_600_000.0,
                keep: keep as usize,
            };
            Some(crate::backup::start_schedule(app.db.clone(), schedule, metrics.clone()).await?)
        }
        _ => None,
    };
    if remote {
        println!("Using the remote database at SRS_DATABASE_URL; back it up with Turso.");
    } else if backups.is_none() {
        eprintln!("SRS_BACKUP_DIR is not set, so no backups are being taken.");
    }
    let result = crate::server::run(app, port).await;
    if let Some(task) = backups {
        task.abort();
    }
    if let Some(task) = metrics_server {
        task.abort();
    }
    result
}
