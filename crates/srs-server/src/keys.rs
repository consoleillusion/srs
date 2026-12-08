//! The server key bundle setting and key rotation, as `src/auth/server-keys.ts`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use base64::Engine;
use serde_json::{json, Value};
use srs_protocol::server_keys::{server_keys_from_secret, ServerKeys};

/// What `SRS_SERVER_KEYS` starts with.
pub const SERVER_KEYS_PREFIX: &str = "srs-keys-v1:";
/// What `SRS_KEY_TRANSITION` starts with.
pub const TRANSITION_PREFIX: &str = "srs-rotate-v1:";

/// A new bundle and its setting.
pub fn create_server_keys() -> (ServerKeys, String) {
    let mut secret = [0u8; 64];
    getrandom::getrandom(&mut secret).expect("random bytes");
    (
        server_keys_from_secret(&secret).expect("64 bytes"),
        format!("{SERVER_KEYS_PREFIX}{}", BASE64.encode(secret)),
    )
}

/// A bundle from its setting.
pub fn parse_server_keys(setting: &str) -> Result<ServerKeys, String> {
    let rest = setting
        .strip_prefix(SERVER_KEYS_PREFIX)
        .ok_or_else(|| format!("SRS_SERVER_KEYS must start with \"{SERVER_KEYS_PREFIX}\""))?;
    let secret = BASE64
        .decode(rest)
        .map_err(|_| "SRS_SERVER_KEYS is not a valid key bundle".to_owned())?;
    server_keys_from_secret(&secret)
        .map_err(|_| "SRS_SERVER_KEYS is not a valid key bundle".to_owned())
}

/// A key transition: when the previous bundle stops, and its signature over the handover.
#[derive(Debug, Clone)]
pub struct Transition {
    pub stop_at: u64,
    pub signature: Vec<u8>,
}

/// A transition from its setting.
pub fn parse_transition(setting: &str) -> Result<Transition, String> {
    let rest = setting
        .strip_prefix(TRANSITION_PREFIX)
        .ok_or_else(|| format!("SRS_KEY_TRANSITION must start with \"{TRANSITION_PREFIX}\""))?;
    let raw = BASE64
        .decode(rest)
        .map_err(|_| "SRS_KEY_TRANSITION is not a valid transition".to_owned())?;
    if raw.len() != 72 {
        return Err("SRS_KEY_TRANSITION is not a valid transition".into());
    }
    Ok(Transition {
        stop_at: u64::from_be_bytes(raw[..8].try_into().unwrap()),
        signature: raw[8..].to_vec(),
    })
}

fn iso(millis: u64) -> String {
    let seconds = (millis / 1000) as i64;
    let days = seconds.div_euclid(86_400);
    let (h, m, s) = (
        (seconds.rem_euclid(86_400)) / 3600,
        (seconds % 3600) / 60,
        seconds % 60,
    );
    let (y, mo, d) = civil_from_days(days);
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{:03}Z",
        millis % 1000
    )
}

/// Days since 1970-01-01 to a calendar date.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `publicBundle`: what `GET /noise/keys` serves.
pub fn public_bundle(
    keys: &ServerKeys,
    rotation: Option<&(ServerKeys, Transition)>,
    now: u64,
) -> Value {
    let mut bundle = json!({
        "version": 1,
        "x25519": BASE64.encode(&keys.public.x25519),
        "ed25519": BASE64.encode(&keys.public.ed25519),
        "fingerprint": keys.fingerprint,
    });
    if let Some((previous, transition)) = rotation {
        if now < transition.stop_at {
            bundle["previous"] = json!({
                "x25519": BASE64.encode(&previous.public.x25519),
                "ed25519": BASE64.encode(&previous.public.ed25519),
                "fingerprint": previous.fingerprint,
            });
            bundle["transition"] = json!({ "stopAt": iso(transition.stop_at), "signature": BASE64.encode(&transition.signature) });
        }
    }
    bundle
}
