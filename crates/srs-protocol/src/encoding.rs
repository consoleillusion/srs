//! Byte encodings shared by the client and the server: length-prefixed field
//! lists and the fixed layout of session certificates, as in
//! `src/protocol/encoding.ts`.

use crate::error::{ProtocolError, Result};

/// The largest integer JavaScript represents exactly. Times are kept within
/// it so the TypeScript and Rust sides accept the same certificates.
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// Join fields, each prefixed with its length as 4 big-endian bytes, so no
/// field can run into the next.
///
/// Fails with `out-of-range` when a field is 2^32 bytes or longer.
pub fn length_prefixed<F: AsRef<[u8]>>(fields: &[F]) -> Result<Vec<u8>> {
    let size = fields.iter().map(|field| 4 + field.as_ref().len()).sum();
    let mut out = Vec::with_capacity(size);
    for field in fields {
        let field = field.as_ref();
        let length = u32::try_from(field.len())
            .map_err(|_| ProtocolError::new("out-of-range", "a field does not fit in 32 bits"))?;
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(field);
    }
    Ok(out)
}

/// Split bytes made by [`length_prefixed`] back into exactly `count` fields.
///
/// Fails with `invalid-encoding` when the bytes do not hold exactly that many fields.
pub fn split_length_prefixed(bytes: &[u8], count: usize) -> Result<Vec<Vec<u8>>> {
    let mut fields = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let Some(prefix) = bytes.get(at..at + 4) else {
            return Err(ProtocolError::new("invalid-encoding", "truncated length"));
        };
        let length = u32::from_be_bytes(prefix.try_into().expect("4 bytes")) as usize;
        at += 4;
        let Some(field) = bytes.get(at..at + length) else {
            return Err(ProtocolError::new("invalid-encoding", "truncated field"));
        };
        fields.push(field.to_vec());
        at += length;
    }
    if fields.len() != count {
        return Err(ProtocolError::new(
            "invalid-encoding",
            format!("expected {count} fields, got {}", fields.len()),
        ));
    }
    Ok(fields)
}

/// Check that a value is exactly the expected number of bytes.
///
/// Fails with `invalid-length` otherwise.
pub fn exactly<'a>(bytes: &'a [u8], length: usize, name: &str) -> Result<&'a [u8]> {
    if bytes.len() != length {
        return Err(ProtocolError::new(
            "invalid-length",
            format!("{name} must be {length} bytes, got {}", bytes.len()),
        ));
    }
    Ok(bytes)
}

/// A session certificate (design book, Session certificates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// The user, 16 bytes.
    pub user_id: Vec<u8>,
    /// The login record, 16 bytes.
    pub login_id: Vec<u8>,
    /// The channel id, 16 bytes.
    pub sid: Vec<u8>,
    /// The channel's handshake hash, 32 bytes.
    pub h: Vec<u8>,
    /// The session's Ed25519 public key, 32 bytes.
    pub session_public: Vec<u8>,
    /// Milliseconds since the epoch.
    pub issued_at: u64,
    /// Milliseconds since the epoch.
    pub expires_at: u64,
}

/// The domain tag that starts every encoded certificate.
pub const CERTIFICATE_TAG: &[u8] = b"srs-cert-v1";

/// Length of an encoded certificate in bytes.
pub const CERTIFICATE_LENGTH: usize = CERTIFICATE_TAG.len() + 16 * 3 + 32 * 2 + 8 * 2;

fn safe_time(value: u64) -> Result<[u8; 8]> {
    if value > MAX_SAFE_INTEGER {
        return Err(ProtocolError::new(
            "out-of-range",
            format!("{value} is not a safe integer"),
        ));
    }
    Ok(value.to_be_bytes())
}

/// Encode a certificate in its fixed layout; these are the bytes the identity
/// key signs.
///
/// Fails with `invalid-certificate` when it expires before it is issued,
/// `invalid-length` when a field has the wrong length, and `out-of-range`
/// when a time is past the largest safe integer.
pub fn encode_certificate(cert: &Certificate) -> Result<Vec<u8>> {
    if cert.expires_at <= cert.issued_at {
        return Err(ProtocolError::new(
            "invalid-certificate",
            "expiresAt must be after issuedAt",
        ));
    }
    let mut out = Vec::with_capacity(CERTIFICATE_LENGTH);
    out.extend_from_slice(CERTIFICATE_TAG);
    out.extend_from_slice(exactly(&cert.user_id, 16, "userId")?);
    out.extend_from_slice(exactly(&cert.login_id, 16, "loginId")?);
    out.extend_from_slice(exactly(&cert.sid, 16, "sid")?);
    out.extend_from_slice(exactly(&cert.h, 32, "h")?);
    out.extend_from_slice(exactly(&cert.session_public, 32, "sessionPublic")?);
    out.extend_from_slice(&safe_time(cert.issued_at)?);
    out.extend_from_slice(&safe_time(cert.expires_at)?);
    Ok(out)
}

/// Decode a certificate from its fixed layout.
///
/// Fails with `invalid-certificate` when the layout, tag or times are wrong.
pub fn decode_certificate(bytes: &[u8]) -> Result<Certificate> {
    if bytes.len() != CERTIFICATE_LENGTH || !bytes.starts_with(CERTIFICATE_TAG) {
        return Err(ProtocolError::new(
            "invalid-certificate",
            "not a version 1 certificate",
        ));
    }
    let mut at = CERTIFICATE_TAG.len();
    let mut take = |length: usize| {
        let field = &bytes[at..at + length];
        at += length;
        field
    };
    let user_id = take(16).to_vec();
    let login_id = take(16).to_vec();
    let sid = take(16).to_vec();
    let h = take(32).to_vec();
    let session_public = take(32).to_vec();
    let issued_at = u64::from_be_bytes(take(8).try_into().expect("8 bytes"));
    let expires_at = u64::from_be_bytes(take(8).try_into().expect("8 bytes"));
    if issued_at > MAX_SAFE_INTEGER || expires_at > MAX_SAFE_INTEGER || expires_at <= issued_at {
        return Err(ProtocolError::new(
            "invalid-certificate",
            "invalid certificate times",
        ));
    }
    Ok(Certificate {
        user_id,
        login_id,
        sid,
        h,
        session_public,
        issued_at,
        expires_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_reverses_join() {
        let fields: [&[u8]; 3] = [b"srs", b"", b"\x00\x01"];
        let joined = length_prefixed(&fields).unwrap();
        assert_eq!(
            split_length_prefixed(&joined, 3).unwrap(),
            fields.map(<[u8]>::to_vec)
        );
    }

    #[test]
    fn split_refuses_the_wrong_count_and_truncation() {
        let joined = length_prefixed(&[b"ab"]).unwrap();
        assert_eq!(
            split_length_prefixed(&joined, 2).unwrap_err().code,
            "invalid-encoding"
        );
        assert_eq!(
            split_length_prefixed(&joined[..5], 1).unwrap_err().code,
            "invalid-encoding"
        );
        assert_eq!(
            split_length_prefixed(&joined[..3], 1).unwrap_err().code,
            "invalid-encoding"
        );
    }
}
