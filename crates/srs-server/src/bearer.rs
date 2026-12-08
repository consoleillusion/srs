//! The bearer transport for deployments behind TLS: OPAQUE registration and
//! login through `/key` (`src/auth/routes.ts`, `src/auth/service/`), bearer
//! sessions (`src/server/session.ts`) and signed requests
//! (`src/auth/signing.ts`).

use serde_json::{json, Map, Value as Json};
use sha2::{Digest, Sha256};
use srs_protocol::accounts::{ed25519_public_key, ed25519_verify};
use srs_protocol::bearer::{signing_message, SigningParts};
use srs_store::Value;

use crate::accounts::{consume, finish, insert_key, purge_expired, KeyRow};
use crate::app::App;
use crate::db::{blob, number, text};
use crate::error::*;
use crate::http::{Req, Resp};
use crate::opaque;
use crate::util::*;

pub const SESSION_TTL_MS: i64 = 24 * 60 * 60_000;
pub const SIGNATURE_WINDOW_MS: i64 = 60_000;
pub const SIGNATURE_HEADER: &str = "x-srs-signature";
pub const TIMESTAMP_HEADER: &str = "x-srs-timestamp";
pub const NONCE_HEADER: &str = "x-srs-nonce";

/// A bearer session, as the session middleware finds it.
#[derive(Clone)]
pub struct Session {
    pub user_id: String,
    pub session_id: String,
    pub key: Vec<u8>,
    pub client_jwk: Option<Json>,
}

/// `sessionKeyId`: the stored id of a session token.
pub fn session_key_id(token: &str) -> Vec<u8> {
    Sha256::digest(format!("srs-session:{}", token.to_lowercase()).as_bytes())[..16].to_vec()
}

fn key_id(value: &str) -> ApiResult<Vec<u8>> {
    uuid_bytes(value).ok_or_else(|| bad_request_at("\"id\" must be a canonical UUID", "id"))
}

fn iso_of(row: &crate::db::Row, column: &str) -> Json {
    iso_value(number(row, column))
}

/// `parsePublicJwk`: an Ed25519 public JWK, or why not.
pub fn parse_public_jwk(value: &Json) -> Result<Json, String> {
    let Some(map) = value.as_object() else {
        return Err("Expected an Ed25519 public JWK".into());
    };
    let x = map.get("x").and_then(Json::as_str).unwrap_or_default();
    if map.get("kty").and_then(Json::as_str) != Some("OKP")
        || map.get("crv").and_then(Json::as_str) != Some("Ed25519")
        || x.is_empty()
        || map.contains_key("d")
    {
        return Err("Expected an Ed25519 public JWK".into());
    }
    if from_b64(x).is_none_or(|k| k.len() != 32) {
        return Err("Ed25519 public key has an invalid length".into());
    }
    Ok(json!({ "kty": "OKP", "crv": "Ed25519", "x": x }))
}

fn client_key(body: &Map<String, Json>) -> ApiResult<Json> {
    parse_public_jwk(body.get("clientPublicKey").unwrap_or(&Json::Null))
        .map_err(|e| bad_request_at(e, "clientPublicKey"))
}

/// A new Ed25519 key pair as JWKs: (public, private).
fn generate_key_pair() -> (Json, Json) {
    let seed = random::<32>();
    let public = ed25519_public_key(&seed).expect("32 bytes");
    (
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64(&public) }),
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64(&public), "d": b64(&seed) }),
    )
}

/// A JSON body checked against a small schema, as `validate`.
fn validate(
    raw: &Json,
    required: &[&str],
    properties: &[(&str, &str, usize, Option<usize>)],
) -> ApiResult<Map<String, Json>> {
    let mut schema_properties = Map::new();
    for (name, kind, min, max) in properties {
        let mut property = json!({ "type": kind });
        if *kind == "string" && *min > 0 {
            property["minLength"] = json!(min);
        }
        if let Some(max) = max {
            property["maxLength"] = json!(max);
        }
        schema_properties.insert((*name).to_owned(), property);
    }
    let schema = json!({ "type": "object", "additionalProperties": false, "required": required, "properties": schema_properties });
    if let Some(failure) = crate::ajv::validate(&schema, raw) {
        let field = failure.field("body");
        return Err(bad_request_at(format!("\"{field}\" is invalid"), field));
    }
    raw.as_object()
        .cloned()
        .ok_or_else(|| bad_request("Request body must be a JSON object"))
}

fn opaque_step<T>(field: &str, result: Result<T, String>) -> ApiResult<T> {
    result.map_err(|_| bad_request_at(format!("\"{field}\" is invalid"), field))
}

fn map_write_error(error: srs_store::StoreError) -> ApiError {
    let message = error.message.to_lowercase();
    if message.contains("unique constraint failed") {
        conflict("A user with that username already exists")
    } else if message.contains("foreign key constraint failed") {
        conflict("The referenced user does not exist")
    } else {
        internal(error.message)
    }
}

fn string(map: &Map<String, Json>, key: &str) -> String {
    map.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned()
}

async fn start_registration(app: &App, body: &Json, client: &str) -> ApiResult<Json> {
    let body = validate(
        body,
        &["type", "username", "registrationRequest", "clientPublicKey"],
        &[
            ("type", "string", 0, None),
            ("username", "string", 1, Some(100)),
            ("displayName", "string", 0, Some(100)),
            ("registrationRequest", "string", 1, None),
            ("clientPublicKey", "object", 0, None),
        ],
    )?;
    let username = string(&body, "username").to_lowercase();
    let public_jwk = client_key(&body)?;
    crate::limits::register(&app.db, client).await?;
    purge_expired(&app.db).await?;
    if app
        .db
        .get(
            "SELECT 1 FROM `user` WHERE lower(`username`) = ? LIMIT 1",
            vec![Value::Text(username.clone())],
        )
        .await?
        .is_some()
    {
        return Err(conflict("A user with that username already exists"));
    }
    let user_id = new_uuid();
    let id = random_uuid();
    let expires_at = now() + crate::accounts::REGISTRATION_TTL_MS;
    let response = opaque_step(
        "registrationRequest",
        opaque::registration_response(&app.opaque, &user_id, &string(&body, "registrationRequest")),
    )?;
    let display = body
        .get("displayName")
        .and_then(Json::as_str)
        .filter(|x| !x.is_empty());
    insert_key(
        &app.db,
        KeyRow {
            id: &id,
            kind: "opaque_registration",
            jwk: Some(public_jwk),
            expires_at: Some(expires_at),
            material: Some(srs_schema::js::stringify(
                &json!({ "username": username, "displayName": display, "userId": user_id }),
            )),
            ..Default::default()
        },
    )
    .await?;
    Ok(
        json!({ "id": id, "type": "opaque_registration", "expiresAt": iso(expires_at), "registrationResponse": response, "serverPublicKey": generate_key_pair().0 }),
    )
}

async fn finish_registration(app: &App, id: &str, body: &Json) -> ApiResult<Json> {
    let body = validate(
        body,
        &["registrationRecord"],
        &[("registrationRecord", "string", 1, None)],
    )?;
    let record = string(&body, "registrationRecord");
    let id_value = key_id(id)?;
    let tx = app.db.begin().await?;
    let result = async {
        let now = now();
        let consumed = consume(&tx, "opaque_registration", &id_value, now, "`material`").await?;
        let pending: Json = text(&consumed, "material")
            .and_then(|t| serde_json::from_str(&t).ok())
            .ok_or_else(|| internal("Stored registration state is missing or invalid"))?;
        let (Some(username), Some(user_text)) = (pending["username"].as_str(), pending["userId"].as_str()) else {
            return Err(internal("Stored registration state is invalid"));
        };
        opaque_step("registrationRecord", opaque::start_login(&app.opaque, &new_uuid(), Some(&record), &opaque::probe_request()).map(|_| ()))?;
        let user = uuid_bytes(user_text).ok_or_else(|| internal("Stored registration state is invalid"))?;
        tx.run(
            "INSERT INTO `user` (`id`, `username`, `display_name`, `owner`) VALUES (?, ?, ?, ?)",
            vec![
                Value::Blob(user.clone()),
                Value::Text(username.into()),
                pending["displayName"].as_str().map_or(Value::Null, |x| Value::Text(x.into())),
                Value::Blob(user.clone()),
            ],
        )
        .await
        .map_err(map_write_error)?;
        tx.run(
            "UPDATE `key` SET `material` = ?, `user_id` = ?, `owner` = ?, `expires_at` = NULL, `consumed_at` = ? WHERE `id` = ?",
            vec![Value::Text(record.clone()), Value::Blob(user.clone()), Value::Blob(user), Value::Integer(now), Value::Blob(id_value.clone())],
        )
        .await?;
        Ok(json!({ "id": id, "type": "opaque_registration", "userId": user_text, "consumedAt": iso(now) }))
    }
    .await;
    finish(tx, result).await
}

async fn start_login(app: &App, body: &Json, client: &str) -> ApiResult<Json> {
    let body = validate(
        body,
        &["type", "username", "startLoginRequest"],
        &[
            ("type", "string", 0, None),
            ("username", "string", 1, Some(100)),
            ("startLoginRequest", "string", 1, None),
            ("clientPublicKey", "object", 0, None),
        ],
    )?;
    let public_jwk = if body.contains_key("clientPublicKey") {
        Some(client_key(&body)?)
    } else {
        None
    };
    let username = string(&body, "username").to_lowercase();
    crate::limits::start(&app.db, &username, client).await?;
    purge_expired(&app.db).await?;
    let user = app
        .db
        .get(
            "SELECT `id` FROM `user` WHERE lower(`username`) = ? LIMIT 1",
            vec![Value::Text(username.clone())],
        )
        .await?;
    let record = match &user {
        Some(user) => app
            .db
            .get(
                "SELECT `material` FROM `key` WHERE `user_id` = ? AND `type` = 'opaque_registration' AND `consumed_at` IS NOT NULL AND `expires_at` IS NULL AND `material` IS NOT NULL ORDER BY `consumed_at` DESC LIMIT 1",
                vec![user.get("id").cloned().unwrap_or(Value::Null)],
            )
            .await?
            .and_then(|row| text(&row, "material")),
        None => None,
    };
    let user_id = match (&record, &user) {
        (Some(_), Some(user)) => blob(user, "id").map(|b| uuid_text(&b)),
        _ => None,
    };
    let identifier = user_id.clone().unwrap_or_else(new_uuid);
    let stored = if user_id.is_some() {
        record.as_deref()
    } else {
        None
    };
    let (state, response) = opaque_step(
        "startLoginRequest",
        opaque::start_login(
            &app.opaque,
            &identifier,
            stored,
            &string(&body, "startLoginRequest"),
        ),
    )?;
    let id = random_uuid();
    let expires_at = now() + crate::accounts::LOGIN_TTL_MS;
    let (server_public, server_private) = generate_key_pair();
    insert_key(
        &app.db,
        KeyRow {
            id: &id,
            kind: "opaque_login_state",
            jwk: Some(server_private),
            client_jwk: public_jwk,
            material: Some(state),
            expires_at: Some(expires_at),
            user_id: user_id.as_deref(),
            ..Default::default()
        },
    )
    .await?;
    crate::limits::track(&app.db, &id, &username).await?;
    Ok(
        json!({ "id": id, "type": "opaque_login_state", "expiresAt": iso(expires_at), "loginResponse": response, "serverPublicKey": server_public }),
    )
}

async fn record(app: &App, action: &str, user: Value) -> ApiResult<()> {
    if app.audit {
        crate::accounts::audit_row(&app.db, user, action, "session", None).await?;
    }
    Ok(())
}

async fn finish_login(app: &App, id: &str, body: &Json) -> ApiResult<Json> {
    let body = validate(
        body,
        &["finishLoginRequest"],
        &[("finishLoginRequest", "string", 1, None)],
    )?;
    let id_value = key_id(id)?;
    let now = now();
    let login = consume(
        &app.db,
        "opaque_login_state",
        &id_value,
        now,
        "`user_id`, `material`, `jwk`, `client_jwk`",
    )
    .await?;
    let user = blob(&login, "user_id");
    let session_key = match (&user, text(&login, "material")) {
        (Some(_), Some(state)) => {
            opaque::finish_login(&state, &string(&body, "finishLoginRequest")).ok()
        }
        _ => None,
    };
    let user_value = user
        .as_deref()
        .map_or(Value::Null, |b| Value::Blob(b.to_vec()));
    let Some(session_key) = session_key else {
        crate::limits::fail(&app.db, &id.to_lowercase()).await?;
        record(app, "login_failed", user_value).await?;
        app.login_outcome(false);
        return Err(unauthorized("Invalid username or password"));
    };
    crate::limits::succeed(&app.db, &id.to_lowercase()).await?;
    record(app, "login", user_value).await?;
    app.login_outcome(true);
    let private_jwk: Json = text(&login, "jwk")
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| internal("Stored login server key is missing or invalid"))?;
    let client_jwk = match text(&login, "client_jwk") {
        Some(t) => Some(
            serde_json::from_str::<Json>(&t)
                .map_err(|_| internal("Stored login client key is missing or invalid"))
                .and_then(|v| parse_public_jwk(&v).map_err(internal))?,
        ),
        None => None,
    };
    let session_id = random_uuid();
    let expires_at = now + SESSION_TTL_MS;
    let user_id = uuid_text(&user.expect("a user"));
    insert_key(
        &app.db,
        KeyRow {
            id: &session_id,
            key: Some(session_key_id(&session_id)),
            kind: "session",
            jwk: Some(private_jwk.clone()),
            client_jwk,
            material: Some(b64(&session_key)),
            expires_at: Some(expires_at),
            user_id: Some(&user_id),
        },
    )
    .await?;
    Ok(json!({
        "sessionId": session_id,
        "userId": user_id,
        "type": "session",
        "expiresAt": iso(expires_at),
        "serverPublicKey": { "kty": "OKP", "crv": "Ed25519", "x": private_jwk["x"] },
    }))
}

/// `POST /key`.
pub async fn post_key(app: &App, req: &Req, client: &str) -> ApiResult<Resp> {
    let body = req.json()?;
    let Some(map) = body.as_object() else {
        return Err(bad_request("Request body must be a JSON object"));
    };
    let Some(kind) = map.get("type").and_then(Json::as_str) else {
        return Err(bad_request_at(
            "\"type\" is required and must be a string",
            "type",
        ));
    };
    let result = match kind {
        "opaque_registration" => start_registration(app, &body, client).await?,
        "opaque_login_state" => start_login(app, &body, client).await?,
        _ => {
            return Err(bad_request_at(
                "\"type\" must be \"opaque_registration\" or \"opaque_login_state\"",
                "type",
            ))
        }
    };
    let location = format!("/key/{}", result["id"].as_str().unwrap_or_default());
    Ok(Resp::json(201, &result).with("location", location))
}

/// `GET /key/:id`.
pub async fn get_key(app: &App, id: &str) -> ApiResult<Resp> {
    let id_value = key_id(id)?;
    purge_expired(&app.db).await?;
    let row = app
        .db
        .get(
            "SELECT `id`, `type`, `expires_at`, `consumed_at`, `user_id` FROM `key` WHERE `id` IN (?, ?) LIMIT 1",
            vec![Value::Blob(id_value), Value::Blob(session_key_id(id))],
        )
        .await?
        .ok_or_else(|| not_found(format!("Key \"{id}\" was not found")))?;
    Ok(Resp::json(
        200,
        &json!({
            "id": id.to_lowercase(),
            "type": text(&row, "type"),
            "expiresAt": iso_of(&row, "expires_at"),
            "consumedAt": iso_of(&row, "consumed_at"),
            "userId": blob(&row, "user_id").map(|b| uuid_text(&b)),
        }),
    ))
}

/// `PATCH /key/:id`.
pub async fn patch_key(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let body = req.json()?;
    let Some(map) = body.as_object() else {
        return Err(bad_request("Request body must be a JSON object"));
    };
    let registration = map.contains_key("registrationRecord");
    let login = map.contains_key("finishLoginRequest");
    if registration == login {
        return Err(bad_request(if registration {
            "Provide either \"registrationRecord\" or \"finishLoginRequest\", not both"
        } else {
            "Request body must contain \"registrationRecord\" or \"finishLoginRequest\""
        }));
    }
    let result = if registration {
        finish_registration(app, id, &body).await?
    } else {
        finish_login(app, id, &body).await?
    };
    Ok(Resp::json(200, &result))
}

/// `DELETE /key/:id`.
pub async fn delete_key(app: &App, id: &str) -> ApiResult<Resp> {
    let changed = app
        .db
        .run(
            "DELETE FROM `key` WHERE `id` IN (?, ?)",
            vec![Value::Blob(key_id(id)?), Value::Blob(session_key_id(id))],
        )
        .await?;
    if changed == 0 {
        return Err(not_found(format!("Key \"{id}\" was not found")));
    }
    Ok(Resp::empty(204))
}

/// The session middleware for a bearer request.
pub async fn session(app: &App, req: &Req) -> ApiResult<Session> {
    let header = req.header("authorization").unwrap_or_default();
    let Some(token) = header.strip_prefix("Bearer ") else {
        return Err(unauthorized("Session is required"));
    };
    if !is_uuid(token) {
        return Err(unauthorized("Invalid session id"));
    }
    let key = session_key_id(token);
    let row = app
        .db
        .get(
            "SELECT `user_id`, `client_jwk` FROM `key` WHERE `id` = ? AND `type` = 'session' AND `consumed_at` IS NULL AND (`expires_at` IS NULL OR `expires_at` > ?)",
            vec![Value::Blob(key.clone()), Value::Integer(now())],
        )
        .await?
        .ok_or_else(|| unauthorized("Invalid or expired session"))?;
    let user = blob(&row, "user_id")
        .ok_or_else(|| unauthorized("Session is not associated with a user"))?;
    Ok(Session {
        user_id: uuid_text(&user),
        session_id: token.to_lowercase(),
        key,
        client_jwk: text(&row, "client_jwk").and_then(|t| serde_json::from_str(&t).ok()),
    })
}

/// `verifySignedRequest`: whether the request was signed; an error when it must be and is not.
pub async fn verify_signed_request(
    app: &App,
    req: &Req,
    session: &Session,
    required: bool,
    public_path: &str,
) -> ApiResult<bool> {
    let (signature, timestamp, nonce) = (
        req.header(SIGNATURE_HEADER),
        req.header(TIMESTAMP_HEADER),
        req.header(NONCE_HEADER),
    );
    if !required && signature.is_none() && timestamp.is_none() && nonce.is_none() {
        return Ok(false);
    }
    let (Some(signature), Some(timestamp), Some(nonce)) = (signature, timestamp, nonce) else {
        return Err(unauthorized("This request must be signed"));
    };
    let now = now();
    let time: f64 = timestamp.parse().unwrap_or(f64::NAN);
    if timestamp.is_empty()
        || !timestamp.bytes().all(|b| b.is_ascii_digit())
        || (now as f64 - time).abs() > SIGNATURE_WINDOW_MS as f64
    {
        return Err(unauthorized(
            "Signature timestamp is missing or outside the allowed window",
        ));
    }
    if !(16..=128).contains(&nonce.len())
        || !nonce
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(unauthorized(
            "Signature nonce must be 16-128 URL-safe characters",
        ));
    }
    let jwk = session
        .client_jwk
        .as_ref()
        .ok_or_else(|| unauthorized("This session has no client key to verify signatures"))?;
    let public = parse_public_jwk(jwk)
        .ok()
        .and_then(|j| from_b64(j["x"].as_str().unwrap_or_default()))
        .ok_or_else(|| internal("Expected an Ed25519 public JWK"))?;
    let message = signing_message(&SigningParts {
        method: &req.method,
        path: public_path,
        session_id: &session.session_id,
        timestamp,
        nonce,
        body: &req.body,
    });
    let bytes = from_b64(signature).unwrap_or_default();
    if !ed25519_verify(&bytes, &message, &public) {
        return Err(unauthorized("Request signature is invalid"));
    }
    app.db
        .run(
            "DELETE FROM `request_nonce` WHERE `expires_at` <= ?",
            vec![Value::Integer(now)],
        )
        .await?;
    let inserted = app
        .db
        .run(
            "INSERT INTO `request_nonce` (`id`, `session_id`, `nonce`, `expires_at`) VALUES (?, ?, ?, ?)",
            vec![Value::Blob(uuid_bytes(&new_uuid()).unwrap()), Value::Blob(session.key.clone()), Value::Text(nonce.into()), Value::Integer(now + 2 * SIGNATURE_WINDOW_MS)],
        )
        .await;
    if inserted.is_err() {
        return Err(unauthorized("Request nonce has already been used"));
    }
    Ok(true)
}
