//! Request signing on the bearer transport, used over TLS (design book,
//! Signed requests), as `signingMessage` in `src/client/crypto.ts`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};

/// The parts of a bearer request that its signature covers.
pub struct SigningParts<'a> {
    /// The method.
    pub method: &'a str,
    /// Path and query, including any mount path.
    pub path: &'a str,
    /// The session id.
    pub session_id: &'a str,
    /// The request time, as sent.
    pub timestamp: &'a str,
    /// The request's one-time nonce.
    pub nonce: &'a str,
    /// The body.
    pub body: &'a [u8],
}

/// The text a bearer request signature covers, one part per line.
pub fn signing_message(parts: &SigningParts) -> Vec<u8> {
    let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(parts.body));
    [
        "srs-signature-v1",
        &parts.method.to_uppercase(),
        parts.path,
        &parts.session_id.to_lowercase(),
        parts.timestamp,
        parts.nonce,
        &digest,
    ]
    .join("\n")
    .into_bytes()
}
