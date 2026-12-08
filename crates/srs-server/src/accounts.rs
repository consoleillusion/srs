//! Accounts over a channel: registration, login and session certificates
//! (`src/auth/channel-accounts.ts`), and logins, password changes, identity
//! revocation, re-keying, resets and disabling users
//! (`src/auth/channel-lifecycle.ts`).

use serde_json::{json, Map, Value as Json};
use sha2::{Digest, Sha256};
use srs_protocol::accounts::{
    ed25519_verify, login_binder, registration_proof_message, verify_certificate,
};
use srs_protocol::encoding::decode_certificate;
use srs_store::Value;

use crate::app::App;
use crate::channels::{ChannelLogin, PendingRekey};
use crate::db::{blob, is_null, number, text, Db, Row};
use crate::error::*;
use crate::http::{Req, Resp};
use crate::opaque;
use crate::util::*;
use crate::validate::{bytes, check, string, uuid_param, Field, Spec};

pub const REGISTRATION_TTL_MS: i64 = 10 * 60_000;
pub const LOGIN_TTL_MS: i64 = 10 * 60_000;
pub const LOGIN_RECORD_TTL_MS: i64 = 24 * 60 * 60_000;
pub const CERTIFICATE_CLOCK_SKEW_MS: i64 = 5 * 60_000;
pub const RESET_TOKEN_TTL_MS: i64 = 60 * 60_000;
pub use srs_protocol::accounts::WRAPPED_IDENTITY_LENGTH;

const USERNAME: Field = Field::Text {
    min: 1,
    max: Some(100),
};
const NON_EMPTY: Field = Field::Text { min: 1, max: None };

const REGISTRATION_START: Spec = Spec {
    required: &["username", "registrationRequest"],
    properties: &[
        ("username", USERNAME),
        (
            "displayName",
            Field::Text {
                min: 0,
                max: Some(100),
            },
        ),
        ("registrationRequest", NON_EMPTY),
    ],
};
const REGISTRATION_FINISH: Spec = Spec {
    required: &[
        "registrationRecord",
        "identityPublic",
        "wrappedIdentity",
        "proof",
    ],
    properties: &[
        ("registrationRecord", NON_EMPTY),
        ("identityPublic", Field::Base64Url),
        ("wrappedIdentity", Field::Base64Url),
        ("proof", Field::Base64Url),
    ],
};
const LOGIN_START: Spec = Spec {
    required: &["username", "startLoginRequest"],
    properties: &[("username", USERNAME), ("startLoginRequest", NON_EMPTY)],
};
const LOGIN_FINISH: Spec = Spec {
    required: &["finishLoginRequest", "binder"],
    properties: &[
        ("finishLoginRequest", NON_EMPTY),
        ("binder", Field::Base64Url),
    ],
};
const SESSION: Spec = Spec {
    required: &["certificate", "signature"],
    properties: &[
        ("certificate", Field::Base64Url),
        ("signature", Field::Base64Url),
    ],
};
const START: Spec = Spec {
    required: &["registrationRequest"],
    properties: &[("registrationRequest", NON_EMPTY)],
};
const PASSWORD: Spec = Spec {
    required: &["registrationRecord", "wrappedIdentity"],
    properties: &[
        ("registrationRecord", NON_EMPTY),
        ("wrappedIdentity", Field::Base64Url),
        ("keepOtherLogins", Field::Boolean),
    ],
};
const RESET_ISSUE: Spec = Spec {
    required: &["userId"],
    properties: &[("userId", Field::Uuid)],
};
const RESET_START: Spec = Spec {
    required: &["token", "registrationRequest"],
    properties: &[
        ("token", Field::Base64Url),
        ("registrationRequest", NON_EMPTY),
    ],
};

fn body(req: &Req, spec: &Spec) -> ApiResult<Map<String, Json>> {
    check(spec, req.json()?)
}

fn blob_value(bytes: &[u8]) -> Value {
    Value::Blob(bytes.to_vec())
}

fn uuid_value(text: &str) -> Value {
    Value::Blob(uuid_bytes(text).expect("a canonical UUID"))
}

/// A row of the key table to insert.
#[derive(Default)]
pub struct KeyRow<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub jwk: Option<Json>,
    pub client_jwk: Option<Json>,
    pub material: Option<String>,
    pub expires_at: Option<i64>,
    pub user_id: Option<&'a str>,
    /// The stored id, when it is not the UUID's bytes (bearer sessions).
    pub key: Option<Vec<u8>>,
}

/// `insertKey`.
pub async fn insert_key(db: &Db, row: KeyRow<'_>) -> ApiResult<()> {
    let user = row.user_id.map_or(Value::Null, uuid_value);
    db.run(
        "INSERT INTO `key` (`id`, `type`, `jwk`, `client_jwk`, `material`, `expires_at`, `user_id`, `owner`) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        vec![
            row.key.map_or_else(|| uuid_value(row.id), Value::Blob),
            Value::Text(row.kind.into()),
            row.jwk.map_or(Value::Null, |j| Value::Text(srs_schema::js::stringify(&j))),
            row.client_jwk.map_or(Value::Null, |j| Value::Text(srs_schema::js::stringify(&j))),
            row.material.map_or(Value::Null, Value::Text),
            row.expires_at.map_or(Value::Null, Value::Integer),
            user.clone(),
            user,
        ],
    )
    .await?;
    Ok(())
}

/// `consume`: mark a pending key used, or a 401.
pub async fn consume(db: &Db, kind: &str, id: &[u8], now: i64, columns: &str) -> ApiResult<Row> {
    let row = db
        .get(
            &format!(
                "UPDATE `key` SET `consumed_at` = ? WHERE `id` = ? AND `type` = ? AND `consumed_at` IS NULL AND `expires_at` IS NOT NULL AND `expires_at` > ? RETURNING {columns}"
            ),
            vec![Value::Integer(now), blob_value(id), Value::Text(kind.into()), Value::Integer(now)],
        )
        .await?;
    row.ok_or_else(|| {
        let what = match kind {
            "session" => "Session",
            "opaque_login_state" => "Login",
            _ => "Registration",
        };
        unauthorized(format!("{what} state is invalid, expired, or already used"))
    })
}

/// `purgeExpired`.
pub async fn purge_expired(db: &Db) -> ApiResult<()> {
    db.run(
        "DELETE FROM `key` WHERE `expires_at` IS NOT NULL AND `expires_at` <= ?",
        vec![Value::Integer(now())],
    )
    .await?;
    Ok(())
}

/// Insert an audit log row.
pub async fn audit_row(
    db: &Db,
    actor: Value,
    action: &str,
    resource: &str,
    resource_id: Option<String>,
) -> ApiResult<()> {
    db.run(
        "INSERT INTO `audit_log` (`id`, `actor`, `action`, `resource`, `resource_id`) VALUES (?, ?, ?, ?, ?)",
        vec![uuid_value(&new_uuid()), actor, Value::Text(action.into()), Value::Text(resource.into()), resource_id.map_or(Value::Null, Value::Text)],
    )
    .await?;
    Ok(())
}

async fn record(app: &App, action: &str, user: Value) -> ApiResult<()> {
    if app.audit {
        audit_row(&app.db, user, action, "session", None).await?;
    }
    Ok(())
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

fn opaque_step<T>(field: &str, result: Result<T, String>) -> ApiResult<T> {
    result.map_err(|_| bad_request_at(format!("\"{field}\" is invalid"), field))
}

/// `probeRecord`: a registration record must work for a login.
fn probe_record(app: &App, record: &str) -> ApiResult<()> {
    opaque_step(
        "registrationRecord",
        opaque::start_login(
            &app.opaque,
            &new_uuid(),
            Some(record),
            &opaque::probe_request(),
        )
        .map(|_| ()),
    )
}

async fn replace_opaque_record(tx: &Db, user_id: &[u8], record: &str, now: i64) -> ApiResult<()> {
    tx.run(
        "DELETE FROM `key` WHERE `user_id` = ? AND `type` = 'opaque_registration' AND `expires_at` IS NULL",
        vec![blob_value(user_id)],
    )
    .await?;
    tx.run(
        "INSERT INTO `key` (`id`, `type`, `material`, `user_id`, `owner`, `consumed_at`) VALUES (?, ?, ?, ?, ?, ?)",
        vec![
            uuid_value(&new_uuid()),
            Value::Text("opaque_registration".into()),
            Value::Text(record.into()),
            blob_value(user_id),
            blob_value(user_id),
            Value::Integer(now),
        ],
    )
    .await?;
    Ok(())
}

async fn current_identity(db: &Db, user_id: &[u8]) -> ApiResult<Option<Row>> {
    Ok(db
        .get(
            "SELECT `id`, `jwk`, `material` FROM `key` WHERE `user_id` = ? AND `type` = 'identity' AND `revoked_at` IS NULL AND `retired_at` IS NULL ORDER BY `updated_at` DESC LIMIT 1",
            vec![blob_value(user_id)],
        )
        .await?)
}

fn identity_public_of(row: &Row) -> ApiResult<Vec<u8>> {
    let jwk: Json = text(row, "jwk")
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| internal("Stored identity key is missing or invalid"))?;
    jwk["x"]
        .as_str()
        .and_then(from_b64)
        .ok_or_else(|| internal("Stored identity key is missing or invalid"))
}

fn identity_jwk(public: &[u8]) -> Json {
    json!({ "kty": "OKP", "crv": "Ed25519", "x": b64(public) })
}

fn stored_json(row: &Row, column: &str, label: &str) -> ApiResult<Map<String, Json>> {
    text(row, column)
        .and_then(|t| serde_json::from_str::<Json>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .ok_or_else(|| internal(format!("Stored {label} is missing or invalid")))
}

/// The channel of a request, or 404 outside one.
fn channel_of(app: &App, req: &Req) -> ApiResult<crate::channels::Channel> {
    let inner = req
        .inner
        .as_ref()
        .ok_or_else(|| not_found("Route not found"))?;
    app.channels
        .get(&inner.sid)
        .ok_or_else(|| not_found("Route not found"))
}

fn logged_in(app: &App, req: &Req) -> ApiResult<(crate::channels::Channel, ChannelLogin, Vec<u8>)> {
    let channel = channel_of(app, req)?;
    let login = channel
        .login
        .clone()
        .ok_or_else(|| unauthorized("Session is required"))?;
    let user = uuid_bytes(&login.user_id).expect("a canonical UUID");
    Ok((channel, login, user))
}

async fn admin(
    app: &App,
    req: &Req,
) -> ApiResult<(crate::channels::Channel, ChannelLogin, Vec<u8>)> {
    let caller = logged_in(app, req)?;
    if !crate::app::roles_of(app, &caller.1.user_id)
        .await?
        .iter()
        .any(|r| r == "admin")
    {
        return Err(forbidden("Only an admin can do this"));
    }
    Ok(caller)
}

/// Commit a transaction's work, rolling back when it failed.
pub async fn finish<T>(tx: crate::db::Tx, result: ApiResult<T>) -> ApiResult<T> {
    match result {
        Ok(value) => {
            tx.commit().await?;
            Ok(value)
        }
        Err(error) => {
            tx.rollback().await;
            Err(error)
        }
    }
}

/// `POST /account/registration`.
pub async fn registration_start(app: &App, req: &Req) -> ApiResult<Resp> {
    channel_of(app, req)?;
    let input = body(req, &REGISTRATION_START)?;
    let username = string(&input, "username").to_lowercase();
    crate::limits::register(&app.db, &req.inner.as_ref().unwrap().client).await?;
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
    let expires_at = now() + REGISTRATION_TTL_MS;
    let response = opaque_step(
        "registrationRequest",
        opaque::registration_response(
            &app.opaque,
            &user_id,
            &string(&input, "registrationRequest"),
        ),
    )?;
    let display = input
        .get("displayName")
        .and_then(Json::as_str)
        .filter(|x| !x.is_empty());
    insert_key(
        &app.db,
        KeyRow {
            id: &id,
            kind: "opaque_registration",
            expires_at: Some(expires_at),
            material: Some(srs_schema::js::stringify(
                &json!({ "username": username, "displayName": display, "userId": user_id }),
            )),
            ..Default::default()
        },
    )
    .await?;
    Ok(Resp::json(
        201,
        &json!({ "id": id, "userId": user_id, "registrationResponse": response, "expiresAt": iso(expires_at) }),
    ))
}

/// `PUT /account/registration/:id`.
pub async fn registration_finish(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let channel = channel_of(app, req)?;
    let input = body(req, &REGISTRATION_FINISH)?;
    let identity_public = bytes(&string(&input, "identityPublic"), "identityPublic")?;
    let wrapped = bytes(&string(&input, "wrappedIdentity"), "wrappedIdentity")?;
    let proof = bytes(&string(&input, "proof"), "proof")?;
    if identity_public.len() != 32 {
        return Err(bad_request_at(
            "\"identityPublic\" must be 32 bytes",
            "identityPublic",
        ));
    }
    if wrapped.len() != WRAPPED_IDENTITY_LENGTH {
        return Err(bad_request_at(
            "\"wrappedIdentity\" has the wrong length",
            "wrappedIdentity",
        ));
    }
    let id_value = uuid_param(id)?;
    let record = string(&input, "registrationRecord");

    let tx = app.db.begin().await?;
    let result = async {
        let now = now();
        let consumed = consume(&tx, "opaque_registration", &id_value, now, "`material`").await?;
        let pending = stored_json(&consumed, "material", "registration state")?;
        let (Some(username), Some(user_text)) = (pending.get("username").and_then(Json::as_str), pending.get("userId").and_then(Json::as_str)) else {
            return Err(internal("Stored registration state is invalid"));
        };
        let user_id = uuid_bytes(user_text).ok_or_else(|| internal("Stored registration state is invalid"))?;
        let message = registration_proof_message(&channel.handshake_hash, &user_id, username, &identity_public).map_err(internal)?;
        if !ed25519_verify(&proof, &message, &identity_public) {
            return Err(bad_request_at("\"proof\" does not verify", "proof"));
        }
        probe_record(app, &record)?;
        tx.run(
            "INSERT INTO `user` (`id`, `username`, `display_name`, `owner`) VALUES (?, ?, ?, ?)",
            vec![
                blob_value(&user_id),
                Value::Text(username.into()),
                pending.get("displayName").and_then(Json::as_str).map_or(Value::Null, |x| Value::Text(x.into())),
                blob_value(&user_id),
            ],
        )
        .await
        .map_err(map_write_error)?;
        tx.run(
            "UPDATE `key` SET `material` = ?, `user_id` = ?, `owner` = ?, `expires_at` = NULL, `consumed_at` = ? WHERE `id` = ?",
            vec![Value::Text(record.clone()), blob_value(&user_id), blob_value(&user_id), Value::Integer(now), blob_value(&id_value)],
        )
        .await?;
        insert_key(
            &tx,
            KeyRow {
                id: &new_uuid(),
                kind: "identity",
                user_id: Some(user_text),
                jwk: Some(identity_jwk(&identity_public)),
                material: Some(b64(&wrapped)),
                ..Default::default()
            },
        )
        .await?;
        Ok(user_text.to_owned())
    }
    .await;
    let user_id = finish(tx, result).await?;
    Ok(Resp::json(201, &json!({ "userId": user_id })))
}

/// `POST /account/login`.
pub async fn login_start(app: &App, req: &Req) -> ApiResult<Resp> {
    channel_of(app, req)?;
    let input = body(req, &LOGIN_START)?;
    let username = string(&input, "username").to_lowercase();
    crate::limits::start(&app.db, &username, &req.inner.as_ref().unwrap().client).await?;
    purge_expired(&app.db).await?;

    let user = app
        .db
        .get(
            "SELECT `id` FROM `user` WHERE lower(`username`) = ? LIMIT 1",
            vec![Value::Text(username.clone())],
        )
        .await?;
    let stored = match &user {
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
    let user_id = match (&stored, &user) {
        (Some(_), Some(user)) => blob(user, "id").map(|b| uuid_text(&b)),
        _ => None,
    };
    let identifier = user_id.clone().unwrap_or_else(new_uuid);
    let record = if user_id.is_some() {
        stored.as_deref()
    } else {
        None
    };
    let (state, response) = opaque_step(
        "startLoginRequest",
        opaque::start_login(
            &app.opaque,
            &identifier,
            record,
            &string(&input, "startLoginRequest"),
        ),
    )?;
    let id = random_uuid();
    let expires_at = now() + LOGIN_TTL_MS;
    insert_key(
        &app.db,
        KeyRow {
            id: &id,
            kind: "opaque_login_state",
            material: Some(state),
            expires_at: Some(expires_at),
            user_id: user_id.as_deref(),
            ..Default::default()
        },
    )
    .await?;
    crate::limits::track(&app.db, &id, &username).await?;
    Ok(Resp::json(
        201,
        &json!({ "id": id, "loginResponse": response, "expiresAt": iso(expires_at) }),
    ))
}

/// `PUT /account/login/:id`.
pub async fn login_finish(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let channel = channel_of(app, req)?;
    let input = body(req, &LOGIN_FINISH)?;
    let id_value = uuid_param(id)?;
    let now = now();
    let login = consume(
        &app.db,
        "opaque_login_state",
        &id_value,
        now,
        "`user_id`, `material`",
    )
    .await?;
    let user = blob(&login, "user_id");
    let session_key = match (&user, text(&login, "material")) {
        (Some(_), Some(state)) => {
            opaque::finish_login(&state, &string(&input, "finishLoginRequest")).ok()
        }
        _ => None,
    };
    let binder = bytes(&string(&input, "binder"), "binder")?;
    let bound = match &session_key {
        Some(key) => login_binder(key, &channel.handshake_hash, &channel.sid)
            .is_ok_and(|expected| equal(&binder, &expected)),
        None => false,
    };
    let user_value = user.as_deref().map_or(Value::Null, blob_value);
    if !bound {
        crate::limits::fail(&app.db, &id.to_lowercase()).await?;
        record(app, "login_failed", user_value).await?;
        app.login_outcome(false);
        return Err(unauthorized("Invalid username or password"));
    }
    let user = user.expect("bound to a user");
    let account = app
        .db
        .get(
            "SELECT `disabled_at` FROM `user` WHERE `id` = ?",
            vec![blob_value(&user)],
        )
        .await?;
    if account
        .as_ref()
        .is_some_and(|row| !is_null(row, "disabled_at"))
    {
        record(app, "login_failed", user_value).await?;
        app.login_outcome(false);
        return Err(unauthorized("Invalid username or password"));
    }
    crate::limits::succeed(&app.db, &id.to_lowercase()).await?;
    record(app, "login", user_value).await?;
    app.login_outcome(true);

    let identity = current_identity(&app.db, &user).await?;
    let login_id = new_uuid();
    let expires_at = now + LOGIN_RECORD_TTL_MS;
    let user_id = uuid_text(&user);
    insert_key(
        &app.db,
        KeyRow {
            id: &login_id,
            kind: "login",
            user_id: Some(&user_id),
            expires_at: Some(expires_at),
            ..Default::default()
        },
    )
    .await?;
    if identity.is_none() {
        let pending = PendingRekey {
            user_id: user_id.clone(),
            login_id: login_id.clone(),
        };
        app.channels
            .update(&channel.sid, |c| c.pending_rekey = Some(pending));
    }
    let reset = app
        .db
        .get(
            "SELECT max(`updated_at`) AS `at` FROM `audit_log` WHERE `action` = 'reset_used' AND `resource_id` = ?",
            vec![Value::Text(user_id.clone())],
        )
        .await
        .ok()
        .flatten();
    let (identity_public, wrapped) = match &identity {
        Some(row) => (
            Json::String(b64(&identity_public_of(row)?)),
            text(row, "material").map_or(Json::Null, Json::String),
        ),
        None => (Json::Null, Json::Null),
    };
    Ok(Resp::json(
        200,
        &json!({
            "loginId": login_id,
            "userId": user_id,
            "expiresAt": iso(expires_at),
            "identityPublic": identity_public,
            "wrappedIdentity": wrapped,
            "rekeyRequired": identity.is_none(),
            "lastReset": iso_value(reset.and_then(|row| number(&row, "at"))),
        }),
    ))
}

/// `POST /account/session`.
pub async fn session(app: &App, req: &Req) -> ApiResult<Resp> {
    let channel = channel_of(app, req)?;
    let input = body(req, &SESSION)?;
    let certificate = bytes(&string(&input, "certificate"), "certificate")?;
    let signature = bytes(&string(&input, "signature"), "signature")?;
    let refused = || unauthorized("Invalid session certificate");
    if channel.login.is_some() {
        return Err(conflict("This channel is already logged in"));
    }
    let cert = decode_certificate(&certificate).map_err(|_| refused())?;
    let now = now();
    let issued_at = cert.issued_at as i64;
    let cert_expires = cert.expires_at as i64;
    if !equal(&cert.sid, &channel.sid)
        || !equal(&cert.h, &channel.handshake_hash)
        || (issued_at - now).abs() > CERTIFICATE_CLOCK_SKEW_MS
        || cert_expires <= now
    {
        return Err(refused());
    }
    let login = app
        .db
        .get(
            "SELECT `user_id`, `expires_at` FROM `key` WHERE `id` = ? AND `type` = 'login' AND `consumed_at` IS NULL AND `expires_at` > ?",
            vec![blob_value(&cert.login_id), Value::Integer(now)],
        )
        .await?;
    let Some(login) = login else {
        return Err(refused());
    };
    let owned = blob(&login, "user_id").is_some_and(|user| equal(&user, &cert.user_id));
    if !owned || number(&login, "expires_at").is_some_and(|at| cert_expires as f64 > at) {
        return Err(refused());
    }
    let identity = current_identity(&app.db, &cert.user_id)
        .await?
        .ok_or_else(refused)?;
    if !verify_certificate(&identity_public_of(&identity)?, &certificate, &signature) {
        return Err(refused());
    }
    let certificate_id = new_uuid();
    let identity_id = blob(&identity, "id")
        .map(|b| uuid_text(&b))
        .unwrap_or_default();
    insert_key(
        &app.db,
        KeyRow {
            id: &certificate_id,
            kind: "certificate",
            user_id: Some(&uuid_text(&cert.user_id)),
            material: Some(srs_schema::js::stringify(&json!({
                "certificate": b64(&certificate),
                "signature": b64(&signature),
                "identityKey": identity_id,
                "acceptedAt": now,
            }))),
            ..Default::default()
        },
    )
    .await?;
    let login = ChannelLogin {
        user_id: uuid_text(&cert.user_id),
        login_id: uuid_text(&cert.login_id),
        session_public: cert.session_public.to_vec(),
        certificate_id: certificate_id.clone(),
        expires_at: cert_expires,
    };
    app.channels.update(&channel.sid, |c| c.login = Some(login));
    Ok(Resp::json(
        201,
        &json!({ "certificateId": certificate_id, "expiresAt": iso(cert_expires) }),
    ))
}

async fn audit(
    app: &App,
    db: &Db,
    action: &str,
    actor: &[u8],
    subject: Option<&[u8]>,
) -> ApiResult<()> {
    if app.audit {
        audit_row(
            db,
            blob_value(actor),
            action,
            "account",
            subject.map(uuid_text),
        )
        .await?;
    }
    Ok(())
}

async fn end_logins(app: &App, tx: &Db, user_id: &[u8], except: Option<&str>) -> ApiResult<()> {
    let rows = tx
        .all("SELECT `id` FROM `key` WHERE `user_id` = ? AND `type` = 'login' AND `consumed_at` IS NULL", vec![blob_value(user_id)])
        .await?;
    for row in rows {
        let Some(raw) = blob(&row, "id") else {
            continue;
        };
        let id = uuid_text(&raw);
        if Some(id.as_str()) == except {
            continue;
        }
        tx.run(
            "UPDATE `key` SET `consumed_at` = ? WHERE `id` = ?",
            vec![Value::Integer(now()), blob_value(&raw)],
        )
        .await?;
        app.channels.end_login(&id);
    }
    Ok(())
}

/// `DELETE /account/login/current`.
pub async fn logout(app: &App, req: &Req) -> ApiResult<Resp> {
    let (_, login, user) = logged_in(app, req)?;
    app.db
        .run(
            "UPDATE `key` SET `consumed_at` = ? WHERE `id` = ? AND `type` = 'login'",
            vec![Value::Integer(now()), uuid_value(&login.login_id)],
        )
        .await?;
    audit(app, &app.db, "logout", &user, Some(&user)).await?;
    app.channels.end_login(&login.login_id);
    Ok(Resp::empty(204))
}

/// `GET /account/logins`.
pub async fn logins(app: &App, req: &Req) -> ApiResult<Resp> {
    let (_, login, user) = logged_in(app, req)?;
    let rows = app
        .db
        .all(
            "SELECT `id`, `updated_at`, `expires_at` FROM `key` WHERE `user_id` = ? AND `type` = 'login' AND `consumed_at` IS NULL AND `expires_at` > ? ORDER BY `updated_at` DESC",
            vec![blob_value(&user), Value::Integer(now())],
        )
        .await?;
    let logins: Vec<Json> = rows
        .iter()
        .map(|row| {
            let id = blob(row, "id").map(|b| uuid_text(&b)).unwrap_or_default();
            json!({
                "id": id,
                "createdAt": iso_value(number(row, "updated_at")),
                "expiresAt": iso_value(number(row, "expires_at")),
                "current": id == login.login_id,
            })
        })
        .collect();
    Ok(Resp::json(200, &json!({ "logins": logins })))
}

/// `DELETE /account/logins/:id`.
pub async fn end_one_login(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let (_, _, user) = logged_in(app, req)?;
    let id = uuid_param(id)?;
    let changed = app
        .db
        .run(
            "UPDATE `key` SET `consumed_at` = ? WHERE `id` = ? AND `user_id` = ? AND `type` = 'login' AND `consumed_at` IS NULL",
            vec![Value::Integer(now()), blob_value(&id), blob_value(&user)],
        )
        .await?;
    if changed == 0 {
        return Err(not_found("Login not found"));
    }
    app.channels.end_login(&uuid_text(&id));
    audit(app, &app.db, "logout", &user, Some(&user)).await?;
    Ok(Resp::empty(204))
}

/// `DELETE /account/logins?others=true`.
pub async fn end_other_logins(app: &App, req: &Req) -> ApiResult<Resp> {
    let (_, login, user) = logged_in(app, req)?;
    if req.query_param("others").as_deref() != Some("true") {
        return Err(bad_request_at(
            "Use ?others=true to end every other login",
            "others",
        ));
    }
    end_logins(app, &app.db, &user, Some(&login.login_id)).await?;
    audit(app, &app.db, "logout_others", &user, Some(&user)).await?;
    Ok(Resp::empty(204))
}

async fn start_for(app: &App, req: &Req, user_id: &str, purpose: &str) -> ApiResult<Resp> {
    let input = body(req, &START)?;
    let id = random_uuid();
    let expires_at = now() + REGISTRATION_TTL_MS;
    let response = opaque_step(
        "registrationRequest",
        opaque::registration_response(&app.opaque, user_id, &string(&input, "registrationRequest")),
    )?;
    insert_key(
        &app.db,
        KeyRow {
            id: &id,
            kind: "opaque_registration",
            expires_at: Some(expires_at),
            material: Some(srs_schema::js::stringify(
                &json!({ "userId": user_id, "purpose": purpose }),
            )),
            ..Default::default()
        },
    )
    .await?;
    Ok(Resp::json(
        201,
        &json!({ "id": id, "registrationResponse": response, "expiresAt": iso(expires_at) }),
    ))
}

async fn consume_for(tx: &Db, id: &str, user_id: &str, purpose: &str) -> ApiResult<()> {
    let row = consume(
        tx,
        "opaque_registration",
        &uuid_param(id)?,
        now(),
        "`material`",
    )
    .await?;
    let pending = stored_json(&row, "material", "registration state")?;
    if pending.get("userId").and_then(Json::as_str) != Some(user_id)
        || pending.get("purpose").and_then(Json::as_str) != Some(purpose)
    {
        return Err(unauthorized(
            "Registration state is invalid, expired, or already used",
        ));
    }
    Ok(())
}

/// `POST /account/password`.
pub async fn password_start(app: &App, req: &Req) -> ApiResult<Resp> {
    let (_, login, _) = logged_in(app, req)?;
    start_for(app, req, &login.user_id, "password").await
}

/// `PUT /account/password/:id`.
pub async fn password_finish(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let (_, login, user) = logged_in(app, req)?;
    let input = body(req, &PASSWORD)?;
    let wrapped = bytes(&string(&input, "wrappedIdentity"), "wrappedIdentity")?;
    if wrapped.len() != WRAPPED_IDENTITY_LENGTH {
        return Err(bad_request_at(
            "\"wrappedIdentity\" has the wrong length",
            "wrappedIdentity",
        ));
    }
    let record = string(&input, "registrationRecord");
    probe_record(app, &record)?;
    let keep = input.get("keepOtherLogins") == Some(&Json::Bool(true));
    let tx = app.db.begin().await?;
    let result = async {
        consume_for(&tx, id, &login.user_id, "password").await?;
        replace_opaque_record(&tx, &user, &record, now()).await?;
        tx.run(
            "UPDATE `key` SET `material` = ? WHERE `user_id` = ? AND `type` = 'identity' AND `revoked_at` IS NULL AND `retired_at` IS NULL",
            vec![Value::Text(b64(&wrapped)), blob_value(&user)],
        )
        .await?;
        if !keep {
            end_logins(app, &tx, &user, Some(&login.login_id)).await?;
        }
        audit(app, &tx, "password_change", &user, Some(&user)).await
    }
    .await;
    finish(tx, result).await?;
    Ok(Resp::empty(204))
}

async fn revoke(app: &App, tx: &Db, actor: &[u8], user: &[u8]) -> ApiResult<()> {
    tx.run(
        "UPDATE `key` SET `revoked_at` = ? WHERE `user_id` = ? AND `type` = 'identity' AND `revoked_at` IS NULL AND `retired_at` IS NULL",
        vec![Value::Integer(now()), blob_value(user)],
    )
    .await?;
    end_logins(app, tx, user, None).await?;
    audit(app, tx, "identity_revoked", actor, Some(user)).await
}

/// `POST /account/identity/revoke`.
pub async fn revoke_own(app: &App, req: &Req) -> ApiResult<Resp> {
    let (_, _, user) = logged_in(app, req)?;
    let tx = app.db.begin().await?;
    let result = revoke(app, &tx, &user, &user).await;
    finish(tx, result).await?;
    Ok(Resp::empty(204))
}

/// `POST /account/users/:id/revoke`.
pub async fn revoke_user(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let (_, _, actor) = admin(app, req).await?;
    let subject = uuid_param(id)?;
    if app
        .db
        .get(
            "SELECT 1 FROM `user` WHERE `id` = ?",
            vec![blob_value(&subject)],
        )
        .await?
        .is_none()
    {
        return Err(not_found("User not found"));
    }
    let tx = app.db.begin().await?;
    let result = revoke(app, &tx, &actor, &subject).await;
    finish(tx, result).await?;
    Ok(Resp::empty(204))
}

fn pending_rekey(app: &App, req: &Req) -> ApiResult<(crate::channels::Channel, PendingRekey)> {
    let channel = channel_of(app, req)?;
    let pending = channel.pending_rekey.clone().ok_or_else(|| {
        unauthorized("Log in first; re-keying follows a login whose identity key was revoked")
    })?;
    Ok((channel, pending))
}

fn new_identity(
    input: &Map<String, Json>,
    h: &[u8],
    user_id: &[u8],
    username: &str,
) -> ApiResult<(Vec<u8>, Vec<u8>)> {
    let identity_public = bytes(&string(input, "identityPublic"), "identityPublic")?;
    let wrapped = bytes(&string(input, "wrappedIdentity"), "wrappedIdentity")?;
    if identity_public.len() != 32 {
        return Err(bad_request_at(
            "\"identityPublic\" must be 32 bytes",
            "identityPublic",
        ));
    }
    if wrapped.len() != WRAPPED_IDENTITY_LENGTH {
        return Err(bad_request_at(
            "\"wrappedIdentity\" has the wrong length",
            "wrappedIdentity",
        ));
    }
    let proof = bytes(&string(input, "proof"), "proof")?;
    let verified = registration_proof_message(h, user_id, username, &identity_public)
        .is_ok_and(|message| ed25519_verify(&proof, &message, &identity_public));
    if !verified {
        return Err(bad_request_at("\"proof\" does not verify", "proof"));
    }
    Ok((identity_public, wrapped))
}

/// `POST /account/rekey`.
pub async fn rekey_start(app: &App, req: &Req) -> ApiResult<Resp> {
    let (_, pending) = pending_rekey(app, req)?;
    start_for(app, req, &pending.user_id, "rekey").await
}

/// `PUT /account/rekey/:id`.
pub async fn rekey_finish(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    let (channel, pending) = pending_rekey(app, req)?;
    let input = body(req, &REGISTRATION_FINISH)?;
    let user = uuid_bytes(&pending.user_id).expect("a canonical UUID");
    let username = app
        .db
        .get(
            "SELECT `username` FROM `user` WHERE `id` = ?",
            vec![blob_value(&user)],
        )
        .await?
        .and_then(|row| text(&row, "username"))
        .unwrap_or_else(|| "undefined".into());
    let (identity_public, wrapped) =
        new_identity(&input, &channel.handshake_hash, &user, &username)?;
    let record = string(&input, "registrationRecord");
    probe_record(app, &record)?;
    let tx = app.db.begin().await?;
    let result = async {
        consume_for(&tx, id, &pending.user_id, "rekey").await?;
        replace_opaque_record(&tx, &user, &record, now()).await?;
        insert_key(
            &tx,
            KeyRow {
                id: &new_uuid(),
                kind: "identity",
                user_id: Some(&pending.user_id),
                jwk: Some(identity_jwk(&identity_public)),
                material: Some(b64(&wrapped)),
                ..Default::default()
            },
        )
        .await?;
        audit(app, &tx, "rekey", &user, Some(&user)).await
    }
    .await;
    finish(tx, result).await?;
    app.channels
        .update(&channel.sid, |c| c.pending_rekey = None);
    Ok(Resp::json(
        201,
        &json!({ "loginId": pending.login_id, "identityPublic": b64(&identity_public) }),
    ))
}

/// `POST /account/resets`.
pub async fn reset_issue(app: &App, req: &Req) -> ApiResult<Resp> {
    if !app.allow_reset {
        return Err(not_found("Route not found"));
    }
    let (_, _, actor) = admin(app, req).await?;
    let input = body(req, &RESET_ISSUE)?;
    let subject = uuid_bytes(&string(&input, "userId")).expect("checked");
    if app
        .db
        .get(
            "SELECT 1 FROM `user` WHERE `id` = ?",
            vec![blob_value(&subject)],
        )
        .await?
        .is_none()
    {
        return Err(not_found("User not found"));
    }
    let token = random::<32>();
    let expires_at = now() + RESET_TOKEN_TTL_MS;
    insert_key(
        &app.db,
        KeyRow {
            id: &new_uuid(),
            kind: "reset_token",
            user_id: Some(&uuid_text(&subject)),
            expires_at: Some(expires_at),
            material: Some(b64(&Sha256::digest(token))),
            ..Default::default()
        },
    )
    .await?;
    audit(app, &app.db, "reset_issued", &actor, Some(&subject)).await?;
    Ok(Resp::json(
        201,
        &json!({ "token": b64(&token), "expiresAt": iso(expires_at) }),
    ))
}

/// `POST /account/reset`.
pub async fn reset_start(app: &App, req: &Req) -> ApiResult<Resp> {
    if !app.allow_reset {
        return Err(not_found("Route not found"));
    }
    channel_of(app, req)?;
    purge_expired(&app.db).await?;
    let input = body(req, &RESET_START)?;
    let hash = b64(&Sha256::digest(bytes(&string(&input, "token"), "token")?));
    let row = app
        .db
        .get(
            "SELECT `id`, `user_id` FROM `key` WHERE `type` = 'reset_token' AND `material` = ? AND `consumed_at` IS NULL AND `expires_at` > ?",
            vec![Value::Text(hash), Value::Integer(now())],
        )
        .await?
        .ok_or_else(|| unauthorized("Reset token is invalid, expired, or already used"))?;
    let user_id = blob(&row, "user_id")
        .map(|b| uuid_text(&b))
        .ok_or_else(|| internal("Expected a UUID"))?;
    let token_id = blob(&row, "id").map(|b| uuid_text(&b)).unwrap_or_default();
    let id = random_uuid();
    let expires_at = now() + REGISTRATION_TTL_MS;
    let response = opaque_step(
        "registrationRequest",
        opaque::registration_response(
            &app.opaque,
            &user_id,
            &string(&input, "registrationRequest"),
        ),
    )?;
    insert_key(
        &app.db,
        KeyRow {
            id: &id,
            kind: "opaque_registration",
            expires_at: Some(expires_at),
            material: Some(srs_schema::js::stringify(
                &json!({ "userId": user_id, "purpose": "reset", "token": token_id }),
            )),
            ..Default::default()
        },
    )
    .await?;
    Ok(Resp::json(
        201,
        &json!({ "id": id, "userId": user_id, "registrationResponse": response, "expiresAt": iso(expires_at) }),
    ))
}

/// `PUT /account/reset/:id`.
pub async fn reset_finish(app: &App, req: &Req, id: &str) -> ApiResult<Resp> {
    if !app.allow_reset {
        return Err(not_found("Route not found"));
    }
    let channel = channel_of(app, req)?;
    let input = body(req, &REGISTRATION_FINISH)?;
    let record = string(&input, "registrationRecord");
    probe_record(app, &record)?;
    let id_value = uuid_param(id)?;
    let tx = app.db.begin().await?;
    let result = async {
        let now = now();
        let row = consume(&tx, "opaque_registration", &id_value, now, "`material`").await?;
        let pending = stored_json(&row, "material", "registration state")?;
        let (Some("reset"), Some(user_text), Some(token)) = (
            pending.get("purpose").and_then(Json::as_str),
            pending.get("userId").and_then(Json::as_str),
            pending.get("token").and_then(Json::as_str),
        ) else {
            return Err(unauthorized("Reset state is invalid, expired, or already used"));
        };
        let used = tx
            .run(
                "UPDATE `key` SET `consumed_at` = ? WHERE `id` = ? AND `type` = 'reset_token' AND `consumed_at` IS NULL AND `expires_at` > ?",
                vec![Value::Integer(now), uuid_value(token), Value::Integer(now)],
            )
            .await?;
        if used == 0 {
            return Err(unauthorized("Reset token is invalid, expired, or already used"));
        }
        let user = uuid_bytes(user_text).ok_or_else(|| internal("Stored registration state is invalid"))?;
        let username = tx
            .get("SELECT `username` FROM `user` WHERE `id` = ?", vec![blob_value(&user)])
            .await?
            .and_then(|row| text(&row, "username"))
            .unwrap_or_else(|| "undefined".into());
        let (identity_public, wrapped) = new_identity(&input, &channel.handshake_hash, &user, &username)?;
        replace_opaque_record(&tx, &user, &record, now).await?;
        tx.run(
            "UPDATE `key` SET `retired_at` = ? WHERE `user_id` = ? AND `type` = 'identity' AND `revoked_at` IS NULL AND `retired_at` IS NULL",
            vec![Value::Integer(now), blob_value(&user)],
        )
        .await?;
        insert_key(
            &tx,
            KeyRow {
                id: &new_uuid(),
                kind: "identity",
                user_id: Some(user_text),
                jwk: Some(identity_jwk(&identity_public)),
                material: Some(b64(&wrapped)),
                ..Default::default()
            },
        )
        .await?;
        end_logins(app, &tx, &user, None).await?;
        audit(app, &tx, "reset_used", &user, Some(&user)).await?;
        Ok(user_text.to_owned())
    }
    .await;
    let user_id = finish(tx, result).await?;
    Ok(Resp::json(201, &json!({ "userId": user_id })))
}

/// `POST /account/users/:id/disable` and `/enable`.
pub async fn set_disabled(app: &App, req: &Req, id: &str, disabled: bool) -> ApiResult<Resp> {
    let (_, _, actor) = admin(app, req).await?;
    let subject = uuid_param(id)?;
    let changed = app
        .db
        .run(
            "UPDATE `user` SET `disabled_at` = ? WHERE `id` = ?",
            vec![
                if disabled {
                    Value::Integer(now())
                } else {
                    Value::Null
                },
                blob_value(&subject),
            ],
        )
        .await?;
    if changed == 0 {
        return Err(not_found("User not found"));
    }
    if disabled {
        end_logins(app, &app.db, &subject, None).await?;
    }
    audit(
        app,
        &app.db,
        if disabled {
            "user_disabled"
        } else {
            "user_enabled"
        },
        &actor,
        Some(&subject),
    )
    .await?;
    Ok(Resp::empty(204))
}

/// Whether a request made through a channel is signed, as the envelope route checks it.
pub fn signature_check(
    channel: &crate::channels::Channel,
    method: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
    signature: &[u8],
    n: u64,
) -> Option<(bool, Vec<u8>)> {
    let login = channel.login.as_ref()?;
    let message =
        srs_protocol::accounts::request_message(&srs_protocol::accounts::SignedRequestParts {
            h: &channel.handshake_hash,
            sid: &channel.sid,
            n,
            method,
            path,
            content_type,
            body,
        })
        .ok()?;
    Some((
        ed25519_verify(signature, &message, &login.session_public),
        message,
    ))
}
