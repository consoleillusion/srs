//! Envelopes: requests and responses sealed inside a Noise channel (design
//! book, Transport), as in `src/protocol/envelope.ts`.

use crate::encoding::{exactly, length_prefixed, split_length_prefixed};
use crate::error::{ProtocolError, Result};
use crate::noise::{decrypt_with_nonce, encrypt_with_nonce};

/// The four bytes that start every envelope.
pub const ENVELOPE_MAGIC: &[u8] = b"SRS1";
/// Magic, channel id and counter.
pub const ENVELOPE_HEADER_LENGTH: usize = 4 + 16 + 8;
/// An Ed25519 signature.
pub const SIGNATURE_LENGTH: usize = 64;
/// Request headers carried inside the channel.
pub const REQUEST_HEADERS: [&str; 3] = ["accept", "content-type", "x-request-id"];
/// Response headers carried inside the channel.
pub const RESPONSE_HEADERS: [&str; 5] = [
    "allow",
    "content-type",
    "location",
    "retry-after",
    "x-request-id",
];

/// A request as it travels inside an envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedRequest {
    /// Upper-case method.
    pub method: String,
    /// Path and query, starting with `/`.
    pub path: String,
    /// Header names and values, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
    /// Empty, or the 64-byte request signature.
    pub signature: Vec<u8>,
}

/// A response as it travels inside an envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedResponse {
    /// The HTTP status.
    pub status: u16,
    /// Header names and values, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
    /// Empty, or the response signature.
    pub signature: Vec<u8>,
}

/// A parsed envelope, before it is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// The channel id, 16 bytes.
    pub sid: Vec<u8>,
    /// The message counter.
    pub n: u64,
    /// The sealed message.
    pub ciphertext: Vec<u8>,
}

/// The associated data of an envelope: magic, channel id and counter.
///
/// Fails with `invalid-length` when the channel id is not 16 bytes.
pub fn envelope_ad(sid: &[u8], n: u64) -> Result<Vec<u8>> {
    Ok([ENVELOPE_MAGIC, exactly(sid, 16, "sid")?, &n.to_be_bytes()].concat())
}

/// Split an envelope into channel id, counter and ciphertext.
///
/// Fails with `invalid-envelope` when it is too short or not `SRS1`.
pub fn parse_envelope(bytes: &[u8]) -> Result<Envelope> {
    if bytes.len() < ENVELOPE_HEADER_LENGTH + 16 || !bytes.starts_with(ENVELOPE_MAGIC) {
        return Err(ProtocolError::new(
            "invalid-envelope",
            "not an SRS1 envelope",
        ));
    }
    Ok(Envelope {
        sid: bytes[4..20].to_vec(),
        n: u64::from_be_bytes(bytes[20..28].try_into().expect("8 bytes")),
        ciphertext: bytes[28..].to_vec(),
    })
}

/// Seal a message under a channel key, as message `n` of channel `sid`.
pub fn seal(key: &[u8; 32], sid: &[u8], n: u64, plaintext: &[u8]) -> Result<Vec<u8>> {
    let ad = envelope_ad(sid, n)?;
    let sealed = encrypt_with_nonce(key, n, &ad, plaintext)?;
    Ok([ad, sealed].concat())
}

/// Open message `n` of channel `sid`.
///
/// Fails with `decrypt-failed` when it was altered, renumbered or moved to another channel.
pub fn open(key: &[u8; 32], sid: &[u8], n: u64, ciphertext: &[u8]) -> Result<Vec<u8>> {
    decrypt_with_nonce(key, n, &envelope_ad(sid, n)?, ciphertext)
}

fn encode_headers(headers: &[(String, String)]) -> Result<Vec<u8>> {
    let fields: Vec<Vec<u8>> = headers
        .iter()
        .flat_map(|(name, value)| [name.to_lowercase().into_bytes(), value.as_bytes().to_vec()])
        .collect();
    length_prefixed(&fields)
}

fn decode_headers(bytes: &[u8]) -> Result<Vec<(String, String)>> {
    let truncated = || ProtocolError::new("invalid-encoding", "truncated header");
    let (mut count, mut at) = (0, 0usize);
    while at < bytes.len() {
        let prefix = bytes.get(at..at + 4).ok_or_else(truncated)?;
        let length = u32::from_be_bytes(prefix.try_into().expect("4 bytes")) as usize;
        at = at.checked_add(4 + length).ok_or_else(truncated)?;
        count += 1;
    }
    if count % 2 != 0 {
        return Err(ProtocolError::new(
            "invalid-encoding",
            "header without a value",
        ));
    }
    let fields = split_length_prefixed(bytes, count)?;
    Ok(fields
        .chunks(2)
        .map(|pair| {
            (
                String::from_utf8_lossy(&pair[0]).into_owned(),
                String::from_utf8_lossy(&pair[1]).into_owned(),
            )
        })
        .collect())
}

/// The plaintext of a sealed request.
pub fn encode_request(request: &SealedRequest) -> Result<Vec<u8>> {
    length_prefixed(&[
        request.method.to_uppercase().into_bytes(),
        request.path.as_bytes().to_vec(),
        encode_headers(&request.headers)?,
        request.body.clone(),
        request.signature.clone(),
    ])
}

/// Read a sealed request's plaintext.
///
/// Fails with `invalid-encoding` when the fields, text, method, path or
/// signature length are wrong.
pub fn decode_request(bytes: &[u8]) -> Result<SealedRequest> {
    let mut fields = split_length_prefixed(bytes, 5)?.into_iter();
    let mut next = || fields.next().expect("five fields");
    let (method, path, headers, body, signature) = (next(), next(), next(), next(), next());
    let text = |bytes: Vec<u8>| {
        String::from_utf8(bytes)
            .map_err(|_| ProtocolError::new("invalid-encoding", "request text is not UTF-8"))
    };
    let method = text(method)?;
    let path = text(path)?;
    let headers = decode_headers(&headers)?;
    let method_ok =
        (1..=10).contains(&method.len()) && method.bytes().all(|b| b.is_ascii_uppercase());
    if !method_ok || !path.starts_with('/') {
        return Err(ProtocolError::new(
            "invalid-encoding",
            "invalid method or path",
        ));
    }
    if !signature.is_empty() && signature.len() != SIGNATURE_LENGTH {
        return Err(ProtocolError::new(
            "invalid-encoding",
            "invalid signature length",
        ));
    }
    Ok(SealedRequest {
        method,
        path,
        headers,
        body,
        signature,
    })
}

/// The plaintext of a sealed response.
pub fn encode_response(response: &SealedResponse) -> Result<Vec<u8>> {
    length_prefixed(&[
        format!("{:03}", response.status).into_bytes(),
        encode_headers(&response.headers)?,
        response.body.clone(),
        response.signature.clone(),
    ])
}

/// Read a sealed response's plaintext.
///
/// Fails with `invalid-encoding` when the fields or status are wrong.
pub fn decode_response(bytes: &[u8]) -> Result<SealedResponse> {
    let mut fields = split_length_prefixed(bytes, 4)?.into_iter();
    let mut next = || fields.next().expect("four fields");
    let (status, headers, body, signature) = (next(), next(), next(), next());
    let valid = status.len() == 3
        && (b'1'..=b'5').contains(&status[0])
        && status[1..].iter().all(u8::is_ascii_digit);
    if !valid {
        return Err(ProtocolError::new("invalid-encoding", "invalid status"));
    }
    let status = std::str::from_utf8(&status)
        .expect("ascii")
        .parse()
        .expect("three digits");
    Ok(SealedResponse {
        status,
        headers: decode_headers(&headers)?,
        body,
        signature,
    })
}
