//! The server key bundle: the `srs1:` fingerprint clients pin, the Noise
//! prologue, and signed key rotation (design book, Server keys), as in
//! `src/protocol/server-keys.ts`.

use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::{ProtocolError, Result};

/// The domain tag of the fingerprint digest.
pub const FINGERPRINT_TAG: &[u8] = b"srs-keys-v1";
/// What every fingerprint starts with.
pub const FINGERPRINT_PREFIX: &str = "srs1:";
/// The domain tag of the Noise prologue.
pub const PROLOGUE_TAG: &[u8] = b"srs-noise-v1";
/// The domain tag of a key transition statement.
pub const TRANSITION_TAG: &[u8] = b"srs-rotate-v1";

/// The public half of a server key bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicServerKeys {
    /// X25519 static key for Noise, 32 bytes.
    pub x25519: Vec<u8>,
    /// Ed25519 signing key, 32 bytes.
    pub ed25519: Vec<u8>,
}

/// A whole server key bundle.
#[derive(Clone)]
pub struct ServerKeys {
    /// The public keys.
    pub public: PublicServerKeys,
    /// X25519 private key, 32 bytes.
    pub x25519_private: [u8; 32],
    /// Ed25519 seed, 32 bytes.
    pub ed25519_private: [u8; 32],
    /// The `srs1:` fingerprint clients pin.
    pub fingerprint: String,
}

const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Lower-case RFC 4648 base32 without padding.
pub fn base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            out.push(BASE32[((buffer >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(BASE32[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn key32(key: &[u8]) -> Result<&[u8; 32]> {
    key.try_into()
        .map_err(|_| ProtocolError::new("invalid-length", "server public keys are 32 bytes each"))
}

/// SHA-256 over the tag and both public keys.
///
/// Fails with `invalid-length` when a key is not 32 bytes.
pub fn fingerprint_digest(keys: &PublicServerKeys) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(FINGERPRINT_TAG);
    hash.update(key32(&keys.x25519)?);
    hash.update(key32(&keys.ed25519)?);
    Ok(hash.finalize().into())
}

/// The `srs1:` fingerprint of a bundle.
pub fn fingerprint(keys: &PublicServerKeys) -> Result<String> {
    Ok(format!(
        "{FINGERPRINT_PREFIX}{}",
        base32(&fingerprint_digest(keys)?)
    ))
}

/// The Noise prologue: the tag and the fingerprint digest.
pub fn prologue(keys: &PublicServerKeys) -> Result<Vec<u8>> {
    Ok([PROLOGUE_TAG, &fingerprint_digest(keys)?].concat())
}

/// Check a bundle against a pinned fingerprint, in constant time.
///
/// Fails with `fingerprint-mismatch` when they differ.
pub fn check_fingerprint(keys: &PublicServerKeys, pinned: &str) -> Result<()> {
    let actual = fingerprint(keys)?;
    let expected = pinned.trim().to_lowercase();
    if actual.as_bytes().ct_eq(expected.as_bytes()).into() {
        Ok(())
    } else {
        Err(ProtocolError::new(
            "fingerprint-mismatch",
            "the server key does not match the pinned fingerprint",
        ))
    }
}

/// The bundle made from its 64-byte secret: the X25519 private key, then
/// the Ed25519 seed.
///
/// Fails with `invalid-length` when the secret is not 64 bytes.
pub fn server_keys_from_secret(secret: &[u8]) -> Result<ServerKeys> {
    if secret.len() != 64 {
        return Err(ProtocolError::new(
            "invalid-length",
            "the server key secret is 64 bytes",
        ));
    }
    let x25519_private: [u8; 32] = secret[..32].try_into().expect("32 bytes");
    let ed25519_private: [u8; 32] = secret[32..].try_into().expect("32 bytes");
    let public = PublicServerKeys {
        x25519: PublicKey::from(&StaticSecret::from(x25519_private))
            .as_bytes()
            .to_vec(),
        ed25519: SigningKey::from_bytes(&ed25519_private)
            .verifying_key()
            .to_bytes()
            .to_vec(),
    };
    let fingerprint = fingerprint(&public)?;
    Ok(ServerKeys {
        public,
        x25519_private,
        ed25519_private,
        fingerprint,
    })
}

/// The bytes the previous signing key signs to hand over to the next bundle.
///
/// Fails with `invalid-length` when a key is not 32 bytes and `out-of-range`
/// when `stop_at` is past the largest safe integer.
pub fn transition_message(
    previous: &PublicServerKeys,
    next: &PublicServerKeys,
    stop_at: u64,
) -> Result<Vec<u8>> {
    if stop_at > crate::encoding::MAX_SAFE_INTEGER {
        return Err(ProtocolError::new(
            "out-of-range",
            format!("{stop_at} is not a safe integer"),
        ));
    }
    Ok([
        TRANSITION_TAG,
        &fingerprint_digest(previous)?,
        key32(&next.x25519)?,
        key32(&next.ed25519)?,
        &stop_at.to_be_bytes(),
    ]
    .concat())
}

/// Check a transition statement against the previous signing key, with
/// strict Ed25519 verification.
///
/// Fails with `invalid-transition` when it does not verify.
pub fn check_transition(
    previous: &PublicServerKeys,
    next: &PublicServerKeys,
    stop_at: u64,
    signature: &[u8],
) -> Result<()> {
    let invalid = || {
        ProtocolError::new(
            "invalid-transition",
            "the key transition statement does not verify",
        )
    };
    let message = transition_message(previous, next, stop_at).map_err(|_| invalid())?;
    let key = key32(&previous.ed25519)
        .ok()
        .and_then(|key| VerifyingKey::from_bytes(key).ok())
        .ok_or_else(invalid)?;
    let signature = Signature::from_slice(signature).map_err(|_| invalid())?;
    key.verify_strict(&message, &signature)
        .map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::base32;

    #[test]
    fn base32_matches_rfc_4648() {
        assert_eq!(base32(b""), "");
        assert_eq!(base32(b"f"), "my");
        assert_eq!(base32(b"foobar"), "mzxw6ytboi");
    }
}
