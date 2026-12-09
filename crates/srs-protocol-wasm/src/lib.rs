//! The SRS wire protocol as WebAssembly (design book, Implementation plan),
//! built with `wasm-bindgen` by `bun run build:wasm`.
//!
//! It exposes the protocol functions that the client uses, with the shapes of
//! the TypeScript ones in `src/protocol/`. `src/client/protocol.ts` wraps them.
//! A failure throws an error whose message is `<code>: <detail>`, with the
//! code of the TypeScript `ProtocolError`.
//!
//! With the `conformance` feature, it also runs the protocol conformance
//! cases, so `spec/protocol-wasm.test.ts` can check the build against every
//! case in `conformance/protocol/`.

use srs_protocol::{
    accounts, encoding, envelope, noise, server_keys, server_keys::PublicServerKeys, ProtocolError,
};
use wasm_bindgen::prelude::*;

/// A protocol failure as a JavaScript error: `<code>: <detail>`.
fn fail(error: ProtocolError) -> JsError {
    JsError::new(&error.to_string())
}

type Out<T> = Result<T, JsError>;

/// A JavaScript number that must be a whole, safe integer, such as a time in milliseconds.
fn safe_integer(value: f64, name: &str) -> Out<u64> {
    if value.fract() != 0.0 || !(0.0..=encoding::MAX_SAFE_INTEGER as f64).contains(&value) {
        return Err(fail(ProtocolError::new(
            "out-of-range",
            format!("{name} must be a safe integer"),
        )));
    }
    Ok(value as u64)
}

fn key32(bytes: &[u8], name: &str) -> Out<[u8; 32]> {
    bytes.try_into().map_err(|_| {
        fail(ProtocolError::new(
            "invalid-length",
            format!("{name} must be 32 bytes"),
        ))
    })
}

fn keys(x25519: &[u8], ed25519: &[u8]) -> PublicServerKeys {
    PublicServerKeys {
        x25519: x25519.to_vec(),
        ed25519: ed25519.to_vec(),
    }
}

/// The version of this module, from its Cargo.toml.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// The result of the handshake's second message.
#[wasm_bindgen(getter_with_clone)]
pub struct HandshakeOut {
    /// The payload of message 2: the 16-byte channel id.
    pub payload: Vec<u8>,
    /// The key for requests.
    #[wasm_bindgen(js_name = initiatorToResponder)]
    pub initiator_to_responder: Vec<u8>,
    /// The key for responses.
    #[wasm_bindgen(js_name = responderToInitiator)]
    pub responder_to_initiator: Vec<u8>,
    /// The handshake hash.
    #[wasm_bindgen(js_name = handshakeHash)]
    pub handshake_hash: Vec<u8>,
}

/// The client side of the Noise NK handshake.
#[wasm_bindgen]
pub struct Initiator(noise::Initiator);

#[wasm_bindgen]
impl Initiator {
    /// Start a handshake with a prologue and the server's static X25519 key.
    #[wasm_bindgen(constructor)]
    pub fn new(prologue: &[u8], responder_static: &[u8]) -> Out<Initiator> {
        noise::Initiator::new(prologue, responder_static, None)
            .map(Initiator)
            .map_err(fail)
    }

    /// Write message 1 with a payload.
    #[wasm_bindgen(js_name = writeMessage1)]
    pub fn write_message_1(&mut self, payload: &[u8]) -> Out<Vec<u8>> {
        self.0.write_message_1(payload).map_err(fail)
    }

    /// Read message 2, returning its payload and the transport keys.
    #[wasm_bindgen(js_name = readMessage2)]
    pub fn read_message_2(&mut self, message: &[u8]) -> Out<HandshakeOut> {
        let (payload, result) = self.0.read_message_2(message).map_err(fail)?;
        Ok(HandshakeOut {
            payload,
            initiator_to_responder: result.initiator_to_responder.to_vec(),
            responder_to_initiator: result.responder_to_initiator.to_vec(),
            handshake_hash: result.handshake_hash.to_vec(),
        })
    }
}

/// The Noise prologue for a server's keys.
#[wasm_bindgen(js_name = srsPrologue)]
pub fn srs_prologue(x25519: &[u8], ed25519: &[u8]) -> Out<Vec<u8>> {
    server_keys::prologue(&keys(x25519, ed25519)).map_err(fail)
}

/// The `srs1:` fingerprint of a server's keys.
#[wasm_bindgen]
pub fn fingerprint(x25519: &[u8], ed25519: &[u8]) -> Out<String> {
    server_keys::fingerprint(&keys(x25519, ed25519)).map_err(fail)
}

/// Check a server's keys against a pinned fingerprint.
#[wasm_bindgen(js_name = checkFingerprint)]
pub fn check_fingerprint(x25519: &[u8], ed25519: &[u8], pinned: &str) -> Out<()> {
    server_keys::check_fingerprint(&keys(x25519, ed25519), pinned).map_err(fail)
}

/// Check a key transition statement that the previous keys signed.
#[wasm_bindgen(js_name = checkTransition)]
pub fn check_transition(
    previous_x25519: &[u8],
    previous_ed25519: &[u8],
    next_x25519: &[u8],
    next_ed25519: &[u8],
    stop_at: f64,
    signature: &[u8],
) -> Out<()> {
    // A stop time that is not a whole, safe number cannot be in a valid statement.
    let stop_at = safe_integer(stop_at, "stopAt").map_err(|_| {
        fail(ProtocolError::new(
            "invalid-transition",
            "the key transition statement does not verify",
        ))
    })?;
    server_keys::check_transition(
        &keys(previous_x25519, previous_ed25519),
        &keys(next_x25519, next_ed25519),
        stop_at,
        signature,
    )
    .map_err(fail)
}

/// Seal a request envelope.
#[wasm_bindgen]
pub fn seal(key: &[u8], sid: &[u8], n: u64, plaintext: &[u8]) -> Out<Vec<u8>> {
    envelope::seal(&key32(key, "key")?, sid, n, plaintext).map_err(fail)
}

/// Open a response envelope's ciphertext.
#[wasm_bindgen]
pub fn open(key: &[u8], sid: &[u8], n: u64, ciphertext: &[u8]) -> Out<Vec<u8>> {
    envelope::open(&key32(key, "key")?, sid, n, ciphertext).map_err(fail)
}

/// A parsed envelope.
#[wasm_bindgen(getter_with_clone)]
pub struct EnvelopeOut {
    /// The channel id.
    pub sid: Vec<u8>,
    /// The counter.
    pub n: u64,
    /// The ciphertext.
    pub ciphertext: Vec<u8>,
}

/// Parse an envelope.
#[wasm_bindgen(js_name = parseEnvelope)]
pub fn parse_envelope(bytes: &[u8]) -> Out<EnvelopeOut> {
    let parsed = envelope::parse_envelope(bytes).map_err(fail)?;
    Ok(EnvelopeOut {
        sid: parsed.sid,
        n: parsed.n,
        ciphertext: parsed.ciphertext,
    })
}

/// Pair up a flat list of header names and values.
fn pairs(flat: Vec<String>) -> Out<Vec<(String, String)>> {
    if !flat.len().is_multiple_of(2) {
        return Err(fail(ProtocolError::new(
            "invalid-encoding",
            "headers must be name and value pairs",
        )));
    }
    Ok(flat
        .chunks(2)
        .map(|p| (p[0].clone(), p[1].clone()))
        .collect())
}

/// Encode a request's plaintext. `headers` is a flat list of names and values.
#[wasm_bindgen(js_name = encodeRequest)]
pub fn encode_request(
    method: &str,
    path: &str,
    headers: Vec<String>,
    body: &[u8],
    signature: &[u8],
) -> Out<Vec<u8>> {
    envelope::encode_request(&envelope::SealedRequest {
        method: method.to_owned(),
        path: path.to_owned(),
        headers: pairs(headers)?,
        body: body.to_vec(),
        signature: signature.to_vec(),
    })
    .map_err(fail)
}

/// A decoded response.
#[wasm_bindgen(getter_with_clone)]
pub struct ResponseOut {
    /// The HTTP status.
    pub status: u16,
    /// The headers, as a flat list of names and values.
    pub headers: Vec<String>,
    /// The body.
    pub body: Vec<u8>,
    /// The server's response signature, or empty.
    pub signature: Vec<u8>,
}

/// Decode a response's plaintext.
#[wasm_bindgen(js_name = decodeResponse)]
pub fn decode_response(bytes: &[u8]) -> Out<ResponseOut> {
    let response = envelope::decode_response(bytes).map_err(fail)?;
    Ok(ResponseOut {
        status: response.status,
        headers: response
            .headers
            .into_iter()
            .flat_map(|(k, v)| [k, v])
            .collect(),
        body: response.body,
        signature: response.signature,
    })
}

/// The message that a new identity key signs as its proof of possession.
#[wasm_bindgen(js_name = registrationProofMessage)]
pub fn registration_proof_message(
    h: &[u8],
    user_id: &[u8],
    username: &str,
    identity_public: &[u8],
) -> Out<Vec<u8>> {
    accounts::registration_proof_message(h, user_id, username, identity_public).map_err(fail)
}

/// The binder that ties a login to its channel.
#[wasm_bindgen(js_name = loginBinder)]
pub fn login_binder(session_key: &[u8], h: &[u8], sid: &[u8]) -> Out<Vec<u8>> {
    accounts::login_binder(session_key, h, sid)
        .map(|b| b.to_vec())
        .map_err(fail)
}

/// Wrap an identity key under a key derived from the OPAQUE export key.
#[wasm_bindgen(js_name = wrapIdentity)]
pub fn wrap_identity(
    export_key: &[u8],
    user_id: &[u8],
    identity_public: &[u8],
    identity_private: &[u8],
    nonce: &[u8],
) -> Out<Vec<u8>> {
    accounts::wrap_identity(
        export_key,
        user_id,
        identity_public,
        identity_private,
        nonce,
    )
    .map_err(fail)
}

/// Unwrap an identity key and check it against its public key.
#[wasm_bindgen(js_name = unwrapIdentity)]
pub fn unwrap_identity(
    export_key: &[u8],
    user_id: &[u8],
    identity_public: &[u8],
    wrapped: &[u8],
) -> Out<Vec<u8>> {
    accounts::unwrap_identity(export_key, user_id, identity_public, wrapped)
        .map(|key| key.to_vec())
        .map_err(fail)
}

/// A signed session certificate.
#[wasm_bindgen(getter_with_clone)]
pub struct SignedCertificate {
    /// The encoded certificate.
    pub certificate: Vec<u8>,
    /// The identity key's signature over it.
    pub signature: Vec<u8>,
}

/// Encode and sign a session certificate with the identity key.
#[allow(clippy::too_many_arguments)]
#[wasm_bindgen(js_name = signCertificate)]
pub fn sign_certificate(
    identity_private: &[u8],
    user_id: &[u8],
    login_id: &[u8],
    sid: &[u8],
    h: &[u8],
    session_public: &[u8],
    issued_at: f64,
    expires_at: f64,
) -> Out<SignedCertificate> {
    let cert = encoding::Certificate {
        user_id: user_id.to_vec(),
        login_id: login_id.to_vec(),
        sid: sid.to_vec(),
        h: h.to_vec(),
        session_public: session_public.to_vec(),
        issued_at: safe_integer(issued_at, "issuedAt")?,
        expires_at: safe_integer(expires_at, "expiresAt")?,
    };
    let (certificate, signature) =
        accounts::sign_certificate(identity_private, &cert).map_err(fail)?;
    Ok(SignedCertificate {
        certificate,
        signature: signature.to_vec(),
    })
}

/// The message that the session key signs for a request.
#[allow(clippy::too_many_arguments)]
#[wasm_bindgen(js_name = requestMessage)]
pub fn request_message(
    h: &[u8],
    sid: &[u8],
    n: u64,
    method: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
) -> Out<Vec<u8>> {
    accounts::request_message(&accounts::SignedRequestParts {
        h,
        sid,
        n,
        method,
        path,
        content_type,
        body,
    })
    .map_err(fail)
}

/// The Ed25519 public key of a 32-byte seed.
#[wasm_bindgen(js_name = ed25519PublicKey)]
pub fn ed25519_public_key(seed: &[u8]) -> Out<Vec<u8>> {
    accounts::ed25519_public_key(seed)
        .map(|k| k.to_vec())
        .map_err(fail)
}

/// Sign a message with an Ed25519 seed.
#[wasm_bindgen(js_name = ed25519Sign)]
pub fn ed25519_sign(message: &[u8], seed: &[u8]) -> Out<Vec<u8>> {
    accounts::ed25519_sign(message, seed)
        .map(|s| s.to_vec())
        .map_err(fail)
}

/// Run one conformance case, given as the JSON text of its file. Returns an
/// empty string when it passes, or why it failed.
#[cfg(feature = "conformance")]
#[wasm_bindgen(js_name = runCase)]
pub fn run_case(text: &str) -> String {
    srs_protocol::conformance::run_case(text).unwrap_or_default()
}
