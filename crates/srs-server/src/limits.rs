//! Login and registration rate limits kept in the database, as `src/auth/limits.ts`.

use srs_store::Value;

use crate::db::{number, text, Db};
use crate::error::{too_many_requests, ApiResult};
use crate::util::{new_uuid, now, uuid_bytes};

pub const STARTS_PER_WINDOW: f64 = 30.0;
pub const WINDOW_MS: i64 = 60_000;
pub const MAX_FAILURES: f64 = 5.0;
pub const LOCK_MS: i64 = 15 * 60_000;
const ATTEMPT_TTL_MS: i64 = 10 * 60_000;

const LIVE: &str = "UPDATE `auth_limit` SET `count` = `count` + 1 WHERE `key` = ? AND `expires_at` > ? RETURNING `count`";

async fn insert(
    db: &Db,
    key: &str,
    count: Option<i64>,
    value: Option<&str>,
    expires_at: i64,
) -> Result<(), srs_store::StoreError> {
    let id = Value::Blob(uuid_bytes(&new_uuid()).unwrap());
    let (sql, params) = match count {
        Some(count) => (
            "INSERT INTO `auth_limit` (`id`, `key`, `count`, `expires_at`) VALUES (?, ?, ?, ?)",
            vec![
                id,
                Value::Text(key.into()),
                Value::Integer(count),
                Value::Integer(expires_at),
            ],
        ),
        None => (
            "INSERT INTO `auth_limit` (`id`, `key`, `value`, `expires_at`) VALUES (?, ?, ?, ?)",
            vec![
                id,
                Value::Text(key.into()),
                value.map_or(Value::Null, |v| Value::Text(v.into())),
                Value::Integer(expires_at),
            ],
        ),
    };
    db.run(sql, params).await.map(|_| ())
}

async fn delete(db: &Db, key: &str) -> ApiResult<()> {
    db.run(
        "DELETE FROM `auth_limit` WHERE `key` = ?",
        vec![Value::Text(key.into())],
    )
    .await?;
    Ok(())
}

async fn bump(db: &Db, key: &str, ttl: i64) -> ApiResult<f64> {
    let now = now();
    let live = || vec![Value::Text(key.into()), Value::Integer(now)];
    if let Some(row) = db.get(LIVE, live()).await? {
        return Ok(number(&row, "count").unwrap_or(1.0));
    }
    delete(db, key).await?;
    match insert(db, key, Some(1), None, now + ttl).await {
        Ok(()) => Ok(1.0),
        Err(_) => Ok(db
            .get(LIVE, live())
            .await?
            .and_then(|row| number(&row, "count"))
            .unwrap_or(1.0)),
    }
}

async fn put(db: &Db, key: &str, value: Option<&str>, ttl: i64) -> ApiResult<()> {
    delete(db, key).await?;
    let _ = insert(db, key, None, value, now() + ttl).await;
    Ok(())
}

async fn take(db: &Db, key: &str) -> ApiResult<Option<String>> {
    let row = db
        .get(
            "SELECT `value` FROM `auth_limit` WHERE `key` = ?",
            vec![Value::Text(key.into())],
        )
        .await?;
    delete(db, key).await?;
    Ok(row.and_then(|row| text(&row, "value")))
}

/// Count a registration start from a client.
pub async fn register(db: &Db, client: &str) -> ApiResult<()> {
    if bump(db, &format!("register:{client}"), WINDOW_MS).await? > STARTS_PER_WINDOW {
        return Err(too_many_requests(
            "Too many registration attempts; try again later",
        ));
    }
    Ok(())
}

/// Count a login start, refusing a locked user.
pub async fn start(db: &Db, username: &str, client: &str) -> ApiResult<()> {
    db.run(
        "DELETE FROM `auth_limit` WHERE `expires_at` <= ?",
        vec![Value::Integer(now())],
    )
    .await?;
    if db
        .get(
            "SELECT 1 AS locked FROM `auth_limit` WHERE `key` = ?",
            vec![Value::Text(format!("lock:{username}"))],
        )
        .await?
        .is_some()
    {
        return Err(too_many_requests("Too many failed logins; try again later"));
    }
    for key in [format!("user:{username}"), format!("client:{client}")] {
        if bump(db, &key, WINDOW_MS).await? > STARTS_PER_WINDOW {
            return Err(too_many_requests(
                "Too many login attempts; try again later",
            ));
        }
    }
    Ok(())
}

/// Remember which user a login attempt is for.
pub async fn track(db: &Db, state_id: &str, username: &str) -> ApiResult<()> {
    put(
        db,
        &format!("attempt:{state_id}"),
        Some(username),
        ATTEMPT_TTL_MS,
    )
    .await
}

/// Count a failed login, locking the user after too many.
pub async fn fail(db: &Db, state_id: &str) -> ApiResult<()> {
    let Some(username) = take(db, &format!("attempt:{state_id}")).await? else {
        return Ok(());
    };
    if bump(db, &format!("fail:{username}"), LOCK_MS).await? >= MAX_FAILURES {
        put(db, &format!("lock:{username}"), None, LOCK_MS).await?;
        delete(db, &format!("fail:{username}")).await?;
    }
    Ok(())
}

/// Clear the failures after a good login.
pub async fn succeed(db: &Db, state_id: &str) -> ApiResult<()> {
    if let Some(username) = take(db, &format!("attempt:{state_id}")).await? {
        delete(db, &format!("fail:{username}")).await?;
    }
    Ok(())
}
