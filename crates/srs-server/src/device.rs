//! SRS inside an app: the database in the app's data folder, migrated on open
//! from the schema files the app carries, and the app's requests answered in
//! process as one owner, as the book's chapter *SRS on a device* specifies.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use srs_schema::migration::{database_objects, plan_migration, state_of, ObjectState};
use srs_store::Value as Sql;

use crate::app::{handle, App, DEFAULT_HANDSHAKES_PER_MINUTE};
use crate::db::Db;
use crate::http::{HttpOptions, Req, WindowLimiter, DEFAULT_MAX_BODY_BYTES};

/// The origin links in documents from a device start with.
pub const DEVICE_ORIGIN: &str = "http://srs.device";
/// The owner's username.
pub const OWNER: &str = "owner";

/// What a request gives back: as the HTTP API would answer it.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    /// The body as JSON, or `Null` when it is empty or not JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

/// An open device store.
#[derive(Clone)]
pub struct Device {
    app: Arc<App>,
    owner: String,
    folder: PathBuf,
}

/// `device.json`: the OPAQUE server setup and the owner's id.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    opaque_server_setup: String,
    owner: String,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write a file whole: to a temporary name, then renamed over the old one.
fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, text).map_err(|e| format!("{}: {e}", partial.display()))?;
    std::fs::rename(&partial, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Migrate the database to the built schema, then record the new state.
async fn migrate(
    db: &Db,
    built: &srs_schema::types::BuiltSchema,
    state_path: &Path,
) -> Result<(), String> {
    let recorded: ObjectState = read_json(state_path)?.unwrap_or_default();
    let wanted = database_objects(built);
    let statements = plan_migration(&wanted, &recorded)?;
    if statements.is_empty() {
        return Ok(());
    }
    let fail = |e: srs_store::StoreError| e.message;
    db.exec("PRAGMA foreign_keys = OFF").await.map_err(fail)?;
    let tx = db.begin().await.map_err(fail)?;
    let mut result = Ok(());
    for statement in &statements {
        if let Err(error) = tx.exec(statement).await {
            result = Err(format!(
                "migrating the device database failed: {}\n  in: {statement}",
                error.message
            ));
            break;
        }
    }
    match result {
        Ok(()) => tx.commit().await.map_err(fail)?,
        Err(error) => {
            tx.rollback().await;
            db.exec("PRAGMA foreign_keys = ON").await.map_err(fail)?;
            return Err(error);
        }
    }
    db.exec("PRAGMA foreign_keys = ON").await.map_err(fail)?;
    write_json(state_path, &state_of(&wanted))
}

impl Device {
    /// Open the store in `folder`, creating it on first use, with the app's
    /// schema files: each file's name and text.
    pub async fn open(folder: &Path, schemas: &[(&str, &str)]) -> Result<Self, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let loaded =
            srs_schema::load::load_schemas_from_texts(&crate::system::SYSTEM_SCHEMAS, schemas)?;
        let built = srs_schema::build::build_schema(&loaded)?;
        let registry = srs_query::registry::build_registry(&built)?;

        let db = Db::embedded(&folder.join("srs.db").display().to_string())
            .await
            .map_err(|e| e.message)?;
        migrate(&db, &built, &folder.join("schema-state.json")).await?;

        let identity_path = folder.join("device.json");
        let identity = match read_json::<Identity>(&identity_path)? {
            Some(identity) => identity,
            None => {
                let identity = Identity {
                    opaque_server_setup: crate::opaque::create_setup(),
                    owner: crate::util::new_uuid(),
                };
                write_json(&identity_path, &identity)?;
                identity
            }
        };
        let owner = crate::util::uuid_bytes(&identity.owner)
            .ok_or("device.json names an owner that is not a UUID")?;
        let exists = db
            .get(
                "SELECT 1 FROM `user` WHERE `id` = ?",
                vec![Sql::Blob(owner.clone())],
            )
            .await
            .map_err(|e| e.message)?
            .is_some();
        if !exists {
            db.run(
                "INSERT INTO `user` (`id`, `username`, `owner`) VALUES (?, ?, ?)",
                vec![
                    Sql::Blob(owner.clone()),
                    Sql::Text(OWNER.into()),
                    Sql::Blob(owner),
                ],
            )
            .await
            .map_err(|e| e.message)?;
        }

        let audit = registry.get("audit_log").is_some();
        let app = App {
            db,
            built,
            registry,
            opaque: crate::opaque::parse_setup(&identity.opaque_server_setup)?,
            server_keys: None,
            bearer: true,
            rotation: None,
            channels: Default::default(),
            http: HttpOptions {
                max_body_bytes: DEFAULT_MAX_BODY_BYTES,
                cors_origins: vec![],
                trusted_proxy_hops: 0,
                rate_limit_per_minute: 0,
                log: false,
            },
            admins: vec![],
            retain_reads: false,
            allow_reset: false,
            audit,
            base: String::new(),
            rate: WindowLimiter::new(0),
            handshakes: WindowLimiter::new(DEFAULT_HANDSHAKES_PER_MINUTE),
            metrics: None,
        };
        Ok(Self {
            app: Arc::new(app),
            owner: identity.owner,
            folder: folder.to_path_buf(),
        })
    }

    /// Answer a request: a method, a path with its query, and a body.
    pub async fn request(&self, method: &str, path: &str, body: Option<Vec<u8>>) -> Answer {
        let (path, query) = match path.split_once('?') {
            Some((p, q)) => (p.to_owned(), q.to_owned()),
            None => (path.to_owned(), String::new()),
        };
        let mut headers = vec![("accept".to_owned(), crate::http::JSON_API.to_owned())];
        if body.is_some() {
            headers.push(("content-type".into(), crate::http::JSON_API.into()));
        }
        let req = Req {
            method: method.to_uppercase(),
            path,
            query,
            headers,
            body: body.unwrap_or_default(),
            peer: "local".into(),
            origin: DEVICE_ORIGIN.into(),
            inner: None,
            local: Some(self.owner.clone()),
        };
        let resp = handle(&self.app, req).await;
        Answer {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        }
    }

    /// Answer a request with a JSON body.
    pub async fn request_json(&self, method: &str, path: &str, body: Option<&Value>) -> Answer {
        self.request(
            method,
            path,
            body.map(|b| srs_schema::js::stringify(b).into_bytes()),
        )
        .await
    }

    /// The owner's id.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// The data folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Close the database. Requests after this fail.
    pub async fn close(&self) {
        self.app.db.close().await;
    }
}

/// A JSON:API document for creating a row, for callers that build one by hand.
pub fn new_resource(kind: &str, attributes: Value) -> Value {
    json!({ "data": { "type": kind, "attributes": attributes } })
}
