//! Checking every retained request signature from the database alone, as
//! `src/db/verify-signatures.ts`.

use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use srs_protocol::accounts::{ed25519_verify, verify_certificate};
use srs_protocol::encoding::{decode_certificate, split_length_prefixed};
use srs_store::Value;

use crate::db::{blob, text, Db, Row};
use crate::util::{from_b64, uuid_text};

/// The outcome for one audit row.
pub struct Checked {
    pub audit_id: String,
    pub action: String,
    pub resource: String,
    pub valid: bool,
    pub reason: Option<String>,
}

fn fail(reason: &str) -> Result<(bool, Option<String>), String> {
    Ok((false, Some(reason.to_owned())))
}

fn bytes(text: &str) -> Result<Vec<u8>, String> {
    from_b64(text).ok_or_else(|| "Invalid base64url".to_owned())
}

async fn check_row(db: &Db, row: &Row) -> Result<(bool, Option<String>), String> {
    let (Some(signature), Some(signed)) = (text(row, "signature"), text(row, "signed_message"))
    else {
        return fail("signature or signed message missing");
    };
    let certificate_id = row.get("certificate_id").cloned().unwrap_or(Value::Null);
    let Some(cert_row) = db
        .get(
            "SELECT `material`, `user_id` FROM `key` WHERE `id` = ? AND `type` = 'certificate'",
            vec![certificate_id],
        )
        .await
        .map_err(|e| e.message)?
    else {
        return fail("certificate not found");
    };
    let stored: Json = serde_json::from_str(&text(&cert_row, "material").unwrap_or_default())
        .map_err(|e| e.to_string())?;
    let field = |name: &str| {
        stored
            .get(name)
            .and_then(Json::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("missing {name}"))
    };
    let certificate = bytes(&field("certificate")?)?;
    let cert = decode_certificate(&certificate).map_err(|e| e.to_string())?;
    let identity_key = field("identityKey")?.replace('-', "");
    let identity_id: Vec<u8> = (0..identity_key.len() / 2)
        .filter_map(|i| u8::from_str_radix(&identity_key[i * 2..i * 2 + 2], 16).ok())
        .collect();
    let Some(identity) = db
        .get("SELECT `jwk`, `user_id`, `revoked_at` FROM `key` WHERE `id` = ? AND `type` = 'identity'", vec![Value::Blob(identity_id)])
        .await
        .map_err(|e| e.message)?
    else {
        return fail("identity key not found");
    };
    if blob(&identity, "user_id").as_deref() != Some(cert.user_id.as_slice()) {
        return fail("identity key belongs to another user");
    }
    let jwk: Json = serde_json::from_str(&text(&identity, "jwk").unwrap_or_default())
        .map_err(|e| e.to_string())?;
    let identity_public = bytes(jwk["x"].as_str().unwrap_or_default())?;
    if !verify_certificate(
        &identity_public,
        &certificate,
        &bytes(&field("signature")?)?,
    ) {
        return fail("certificate signature does not verify");
    }
    let revoked = crate::db::number(&identity, "revoked_at");
    let accepted = stored
        .get("acceptedAt")
        .and_then(Json::as_f64)
        .unwrap_or(f64::NAN);
    if revoked.is_some_and(|at| at <= accepted) {
        return fail("certificate accepted after its identity key was revoked");
    }
    let message = bytes(&signed)?;
    if !ed25519_verify(&bytes(&signature)?, &message, &cert.session_public) {
        return fail("request signature does not verify");
    }
    let fields = split_length_prefixed(&message, 8).map_err(|e| e.to_string())?;
    let body = text(row, "body").unwrap_or_default();
    if fields[7].as_slice() != Sha256::digest(body.as_bytes()).as_slice() {
        return fail("retained body does not match the signed hash");
    }
    if fields[1] != cert.h || fields[2] != cert.sid {
        return fail("signed message names another channel");
    }
    Ok(if revoked.is_some() {
        (
            true,
            Some("made before its identity key was revoked".into()),
        )
    } else {
        (true, None)
    })
}

/// `verifyRetainedSignatures`.
pub async fn verify_retained_signatures(db: &Db) -> Result<Vec<Checked>, String> {
    let rows = db
        .all(
            "SELECT `id`, `action`, `resource`, `signature`, `certificate_id`, `signed_message`, `body` FROM `audit_log` WHERE `certificate_id` IS NOT NULL ORDER BY `updated_at`",
            vec![],
        )
        .await
        .map_err(|e| e.message)?;
    let mut out = Vec::new();
    for row in rows {
        let (valid, reason) = match check_row(db, &row).await {
            Ok(outcome) => outcome,
            Err(error) => (false, Some(format!("malformed record: {error}"))),
        };
        out.push(Checked {
            audit_id: blob(&row, "id")
                .map(|b| uuid_text(&b))
                .or_else(|| text(&row, "id"))
                .unwrap_or_default(),
            action: text(&row, "action").unwrap_or_default(),
            resource: text(&row, "resource").unwrap_or_default(),
            valid,
            reason,
        });
    }
    Ok(out)
}
