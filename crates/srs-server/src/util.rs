//! Small shared pieces: time, UUIDs and base64url, as `src/server/uuid.ts`
//! and `src/auth/service/helpers.ts`.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use base64::Engine;

/// Milliseconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `new Date(ms).toISOString()`.
pub fn iso(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let ms = millis.rem_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (y, mo, d) = crate::keys::civil_from_days(days);
    let year = if (0..=9999).contains(&y) {
        format!("{y:04}")
    } else if y < 0 {
        format!("-{:06}", -y)
    } else {
        format!("+{y:06}")
    };
    format!(
        "{year}-{mo:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// `iso` of a stored value: `null` when missing.
pub fn iso_value(value: Option<f64>) -> serde_json::Value {
    match value {
        Some(ms) if ms.is_finite() => serde_json::Value::String(iso(ms as i64)),
        _ => serde_json::Value::Null,
    }
}

/// Random bytes.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).expect("random bytes");
    bytes
}

/// A new UUIDv7, as `newUuid`.
pub fn new_uuid() -> String {
    let mut bytes = random::<16>();
    let time = now() as u64;
    bytes[..6].copy_from_slice(&time.to_be_bytes()[2..]);
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid_text(&bytes)
}

/// A random UUIDv4, as `crypto.randomUUID()`.
pub fn random_uuid() -> String {
    let mut bytes = random::<16>();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid_text(&bytes)
}

/// Sixteen bytes as a lower-case UUID.
pub fn uuid_text(bytes: &[u8]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Whether text is a UUID in canonical form, either case.
pub fn is_uuid(value: &str) -> bool {
    srs_query::ids::is_uuid(value)
}

/// A canonical UUID's sixteen bytes.
pub fn uuid_bytes(value: &str) -> Option<Vec<u8>> {
    srs_query::ids::uuid_to_bytes(value)
}

/// Unpadded base64url.
pub fn b64(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

/// Bytes from base64url, as `base64UrlToBytes` (padding and the standard
/// alphabet are refused).
pub fn from_b64(text: &str) -> Option<Vec<u8>> {
    BASE64.decode(text).ok()
}

/// Hex of bytes.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Two byte strings are equal, in constant time for equal lengths.
pub fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_matches_javascript() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    }

    #[test]
    fn uuids_are_version_7() {
        let id = new_uuid();
        assert!(is_uuid(&id));
        assert_eq!(&id[14..15], "7");
    }
}
