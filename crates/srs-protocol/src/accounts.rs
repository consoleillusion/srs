//! Accounts over the channel: registration proofs, login binders, the
//! wrapped identity key, session certificates and signed requests (design
//! book, Accounts and login, Signed requests), as in `src/protocol/accounts.ts`.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::encoding::{encode_certificate, exactly, length_prefixed, Certificate};
use crate::error::{ProtocolError, Result};

/// The nonce of a wrapped identity key.
pub const WRAP_NONCE_LENGTH: usize = 24;
/// Nonce, the 32-byte key and the tag.
pub const WRAPPED_IDENTITY_LENGTH: usize = WRAP_NONCE_LENGTH + 32 + 16;

/// The Ed25519 public key of a 32-byte seed.
pub fn ed25519_public_key(seed: &[u8]) -> Result<[u8; 32]> {
    Ok(signing_key(seed)?.verifying_key().to_bytes())
}

fn signing_key(seed: &[u8]) -> Result<SigningKey> {
    let seed: &[u8; 32] = seed
        .try_into()
        .map_err(|_| ProtocolError::new("invalid-length", "an Ed25519 seed is 32 bytes"))?;
    Ok(SigningKey::from_bytes(seed))
}

/// Sign a message with an Ed25519 seed.
pub fn ed25519_sign(message: &[u8], seed: &[u8]) -> Result<[u8; 64]> {
    Ok(signing_key(seed)?.sign(message).to_bytes())
}

/// Strict Ed25519 verification; any malformed input is simply not valid.
pub fn ed25519_verify(signature: &[u8], message: &[u8], public_key: &[u8]) -> bool {
    let (Ok(signature), Ok(key)) = (
        Signature::from_slice(signature),
        <&[u8; 32]>::try_from(public_key),
    ) else {
        return false;
    };
    VerifyingKey::from_bytes(key).is_ok_and(|key| key.verify_strict(message, &signature).is_ok())
}

/// What a new account's identity key signs to prove it holds the key.
pub fn registration_proof_message(
    h: &[u8],
    user_id: &[u8],
    username: &str,
    identity_public: &[u8],
) -> Result<Vec<u8>> {
    length_prefixed(&[
        b"srs-register-v1".as_slice(),
        exactly(h, 32, "h")?,
        exactly(user_id, 16, "userId")?,
        username.as_bytes(),
        exactly(identity_public, 32, "identityPublic")?,
    ])
}

/// The binder that ties an OPAQUE login to the channel it ran in.
pub fn login_binder(session_key: &[u8], h: &[u8], sid: &[u8]) -> Result<[u8; 32]> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(session_key).expect("any key length");
    mac.update(b"srs-bind-v1");
    mac.update(exactly(h, 32, "h")?);
    mac.update(exactly(sid, 16, "sid")?);
    Ok(mac.finalize().into_bytes().into())
}

/// The key that wraps the identity key, derived from the OPAQUE export key.
pub fn wrap_key(export_key: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(&[]), export_key)
        .expand(b"srs-identity-wrap-v1", key.as_mut())
        .expect("32 bytes is a valid length");
    key
}

fn wrap_ad(user_id: &[u8], identity_public: &[u8]) -> Result<Vec<u8>> {
    Ok([
        exactly(user_id, 16, "userId")?,
        exactly(identity_public, 32, "identityPublic")?,
    ]
    .concat())
}

/// Encrypt the identity key under the export key: nonce then ciphertext.
pub fn wrap_identity(
    export_key: &[u8],
    user_id: &[u8],
    identity_public: &[u8],
    identity_private: &[u8],
    nonce: &[u8],
) -> Result<Vec<u8>> {
    let nonce = exactly(nonce, WRAP_NONCE_LENGTH, "nonce")?;
    let aad = wrap_ad(user_id, identity_public)?;
    let msg = exactly(identity_private, 32, "identityPrivate")?;
    let sealed = XChaCha20Poly1305::new(wrap_key(export_key).as_ref().into())
        .encrypt(nonce.into(), Payload { msg, aad: &aad })
        .map_err(|_| ProtocolError::new("encrypt-failed", "encryption failed"))?;
    Ok([nonce, &sealed].concat())
}

/// Decrypt the identity key and check it matches its public key.
///
/// Fails with `unwrap-failed` for a wrong length, a wrong export key, or a
/// key that does not match.
pub fn unwrap_identity(
    export_key: &[u8],
    user_id: &[u8],
    identity_public: &[u8],
    wrapped: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    let failed = |message: &str| ProtocolError::new("unwrap-failed", message.to_owned());
    if wrapped.len() != WRAPPED_IDENTITY_LENGTH {
        return Err(failed("wrapped identity key has the wrong length"));
    }
    let aad = wrap_ad(user_id, identity_public)?;
    let (nonce, sealed) = wrapped.split_at(WRAP_NONCE_LENGTH);
    let private = XChaCha20Poly1305::new(wrap_key(export_key).as_ref().into())
        .decrypt(
            nonce.into(),
            Payload {
                msg: sealed,
                aad: &aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| failed("the identity key could not be unwrapped"))?;
    let public = ed25519_public_key(&private)?;
    if !bool::from(public.as_slice().ct_eq(identity_public)) {
        return Err(failed("the identity key does not match its public key"));
    }
    Ok(private)
}

/// A certificate in its fixed layout and the identity key's signature over it.
pub fn sign_certificate(
    identity_private: &[u8],
    cert: &Certificate,
) -> Result<(Vec<u8>, [u8; 64])> {
    let certificate = encode_certificate(cert)?;
    let signature = ed25519_sign(&certificate, identity_private)?;
    Ok((certificate, signature))
}

/// Whether the identity key signed this certificate.
pub fn verify_certificate(identity_public: &[u8], certificate: &[u8], signature: &[u8]) -> bool {
    ed25519_verify(signature, certificate, identity_public)
}

/// What the session key signs for each request in the channel.
pub struct SignedRequestParts<'a> {
    /// The channel's handshake hash, 32 bytes.
    pub h: &'a [u8],
    /// The channel id, 16 bytes.
    pub sid: &'a [u8],
    /// The envelope counter.
    pub n: u64,
    /// The method.
    pub method: &'a str,
    /// Path and query.
    pub path: &'a str,
    /// The content type, or empty.
    pub content_type: &'a str,
    /// The body.
    pub body: &'a [u8],
}

/// The bytes a request signature covers.
pub fn request_message(parts: &SignedRequestParts) -> Result<Vec<u8>> {
    length_prefixed(&[
        b"srs-req-v1".as_slice(),
        exactly(parts.h, 32, "h")?,
        exactly(parts.sid, 16, "sid")?,
        &parts.n.to_be_bytes(),
        parts.method.to_uppercase().as_bytes(),
        parts.path.as_bytes(),
        parts.content_type.as_bytes(),
        &Sha256::digest(parts.body),
    ])
}
