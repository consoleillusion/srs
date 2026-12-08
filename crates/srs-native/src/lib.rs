//! The native module Bun loads while Rust replaces SRS piece by piece
//! (design book, Implementation plan). It exposes the Rust protocol
//! (`srs-protocol`) to the server; `src/native/protocol.ts` picks it or the
//! TypeScript protocol by the `SRS_IMPL_PROTOCOL` setting.
//!
//! A failure reaches JavaScript as an `Error` whose message is
//! `<code>: <detail>`, which `src/native/protocol.ts` turns back into a
//! `ProtocolError` with the same code.

use napi::bindgen_prelude::{BigInt, Buffer};
use napi_derive::napi;
use srs_protocol::{
    accounts, bearer, encoding, envelope, noise, replay, server_keys, ProtocolError,
};

fn fail(error: ProtocolError) -> napi::Error {
    napi::Error::from_reason(format!("{}: {}", error.code, error.message))
}

fn counter(n: BigInt) -> napi::Result<u64> {
    let (negative, value, lossless) = n.get_u64();
    if negative || !lossless {
        return Err(fail(ProtocolError::new(
            "out-of-range",
            "counter out of range",
        )));
    }
    Ok(value)
}

fn time(value: f64) -> napi::Result<u64> {
    if value.fract() != 0.0 || !(0.0..=encoding::MAX_SAFE_INTEGER as f64).contains(&value) {
        return Err(fail(ProtocolError::new(
            "out-of-range",
            format!("{value} is not a safe integer"),
        )));
    }
    Ok(value as u64)
}

fn key32(bytes: &[u8], name: &str) -> napi::Result<[u8; 32]> {
    bytes.try_into().map_err(|_| {
        fail(ProtocolError::new(
            "invalid-length",
            format!("{name} must be 32 bytes"),
        ))
    })
}

/// The version of this module, from its Cargo.toml.
#[napi]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Join fields, each prefixed with its length as 4 big-endian bytes.
#[napi]
pub fn length_prefixed(fields: Vec<Buffer>) -> napi::Result<Buffer> {
    encoding::length_prefixed(&fields)
        .map(Buffer::from)
        .map_err(fail)
}

/// Split length-prefixed bytes into exactly `count` fields.
#[napi]
pub fn split_length_prefixed(bytes: Buffer, count: u32) -> napi::Result<Vec<Buffer>> {
    encoding::split_length_prefixed(&bytes, count as usize)
        .map(|fields| fields.into_iter().map(Buffer::from).collect())
        .map_err(fail)
}

/// A decoded session certificate.
#[napi(object)]
pub struct Certificate {
    pub user_id: Buffer,
    pub login_id: Buffer,
    pub sid: Buffer,
    pub h: Buffer,
    pub session_public: Buffer,
    pub issued_at: f64,
    pub expires_at: f64,
}

/// Decode a session certificate.
#[napi]
pub fn decode_certificate(bytes: Buffer) -> napi::Result<Certificate> {
    let cert = encoding::decode_certificate(&bytes).map_err(fail)?;
    Ok(Certificate {
        user_id: cert.user_id.into(),
        login_id: cert.login_id.into(),
        sid: cert.sid.into(),
        h: cert.h.into(),
        session_public: cert.session_public.into(),
        issued_at: cert.issued_at as f64,
        expires_at: cert.expires_at as f64,
    })
}

/// A server key bundle.
#[napi(object)]
pub struct ServerKeys {
    pub x25519: Buffer,
    pub ed25519: Buffer,
    pub x25519_private: Buffer,
    pub ed25519_private: Buffer,
    pub fingerprint: String,
}

fn public_keys(x25519: &[u8], ed25519: &[u8]) -> server_keys::PublicServerKeys {
    server_keys::PublicServerKeys {
        x25519: x25519.to_vec(),
        ed25519: ed25519.to_vec(),
    }
}

/// The server key bundle made from its 64-byte secret.
#[napi]
pub fn server_keys_from_secret(secret: Buffer) -> napi::Result<ServerKeys> {
    let keys = server_keys::server_keys_from_secret(&secret).map_err(fail)?;
    Ok(ServerKeys {
        x25519: keys.public.x25519.clone().into(),
        ed25519: keys.public.ed25519.clone().into(),
        x25519_private: keys.x25519_private.to_vec().into(),
        ed25519_private: keys.ed25519_private.to_vec().into(),
        fingerprint: keys.fingerprint.clone(),
    })
}

/// The Noise prologue for a bundle.
#[napi]
pub fn srs_prologue(x25519: Buffer, ed25519: Buffer) -> napi::Result<Buffer> {
    server_keys::prologue(&public_keys(&x25519, &ed25519))
        .map(Buffer::from)
        .map_err(fail)
}

/// The bytes the previous signing key signs to hand over to the next bundle.
#[napi]
pub fn transition_message(
    previous_x25519: Buffer,
    previous_ed25519: Buffer,
    next_x25519: Buffer,
    next_ed25519: Buffer,
    stop_at: f64,
) -> napi::Result<Buffer> {
    server_keys::transition_message(
        &public_keys(&previous_x25519, &previous_ed25519),
        &public_keys(&next_x25519, &next_ed25519),
        time(stop_at)?,
    )
    .map(Buffer::from)
    .map_err(fail)
}

/// Check a key transition statement; fails with `invalid-transition`.
#[napi]
pub fn check_transition(
    previous_x25519: Buffer,
    previous_ed25519: Buffer,
    next_x25519: Buffer,
    next_ed25519: Buffer,
    stop_at: f64,
    signature: Buffer,
) -> napi::Result<()> {
    let invalid = || {
        fail(ProtocolError::new(
            "invalid-transition",
            "the key transition statement does not verify",
        ))
    };
    let stop_at = time(stop_at).map_err(|_| invalid())?;
    server_keys::check_transition(
        &public_keys(&previous_x25519, &previous_ed25519),
        &public_keys(&next_x25519, &next_ed25519),
        stop_at,
        &signature,
    )
    .map_err(fail)
}

/// The X25519 public key of a private key.
#[napi]
pub fn x25519_public_key(private_key: Buffer) -> napi::Result<Buffer> {
    Ok(
        noise::KeyPair::from_private(key32(&private_key, "private key")?)
            .public_key
            .to_vec()
            .into(),
    )
}

/// What a finished handshake gives the server.
#[napi(object)]
pub struct HandshakeOutput {
    pub message: Buffer,
    pub initiator_to_responder: Buffer,
    pub responder_to_initiator: Buffer,
    pub handshake_hash: Buffer,
}

/// The server side of a Noise NK handshake.
#[napi]
pub struct NoiseResponder {
    inner: noise::Responder,
}

#[napi]
impl NoiseResponder {
    /// Start a handshake with the server's static private key.
    #[napi(constructor)]
    pub fn new(prologue: Buffer, static_private: Buffer) -> napi::Result<Self> {
        let static_key = noise::KeyPair::from_private(key32(&static_private, "static key")?);
        Ok(Self {
            inner: noise::Responder::new(&prologue, static_key, None).map_err(fail)?,
        })
    }

    /// Read message 1, returning its payload.
    #[napi]
    pub fn read_message_1(&mut self, message: Buffer) -> napi::Result<Buffer> {
        self.inner
            .read_message_1(&message)
            .map(Buffer::from)
            .map_err(fail)
    }

    /// Write message 2 carrying a payload.
    #[napi]
    pub fn write_message_2(&mut self, payload: Buffer) -> napi::Result<HandshakeOutput> {
        let (message, result) = self.inner.write_message_2(&payload).map_err(fail)?;
        Ok(HandshakeOutput {
            message: message.into(),
            initiator_to_responder: result.initiator_to_responder.to_vec().into(),
            responder_to_initiator: result.responder_to_initiator.to_vec().into(),
            handshake_hash: result.handshake_hash.to_vec().into(),
        })
    }
}

/// A parsed envelope.
#[napi(object)]
pub struct Envelope {
    pub sid: Buffer,
    pub n: BigInt,
    pub ciphertext: Buffer,
}

/// Split an envelope into channel id, counter and ciphertext.
#[napi]
pub fn parse_envelope(bytes: Buffer) -> napi::Result<Envelope> {
    let parsed = envelope::parse_envelope(&bytes).map_err(fail)?;
    Ok(Envelope {
        sid: parsed.sid.into(),
        n: BigInt::from(parsed.n),
        ciphertext: parsed.ciphertext.into(),
    })
}

/// Seal a message under a channel key, as message `n` of channel `sid`.
#[napi]
pub fn seal(key: Buffer, sid: Buffer, n: BigInt, plaintext: Buffer) -> napi::Result<Buffer> {
    envelope::seal(&key32(&key, "key")?, &sid, counter(n)?, &plaintext)
        .map(Buffer::from)
        .map_err(fail)
}

/// Open message `n` of channel `sid`.
#[napi]
pub fn open(key: Buffer, sid: Buffer, n: BigInt, ciphertext: Buffer) -> napi::Result<Buffer> {
    envelope::open(&key32(&key, "key")?, &sid, counter(n)?, &ciphertext)
        .map(Buffer::from)
        .map_err(fail)
}

/// A request as carried inside an envelope.
#[napi(object)]
pub struct SealedRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<Vec<String>>,
    pub body: Buffer,
    pub signature: Buffer,
}

/// Read a sealed request's plaintext.
#[napi]
pub fn decode_request(bytes: Buffer) -> napi::Result<SealedRequest> {
    let request = envelope::decode_request(&bytes).map_err(fail)?;
    Ok(SealedRequest {
        method: request.method,
        path: request.path,
        headers: request
            .headers
            .into_iter()
            .map(|(name, value)| vec![name, value])
            .collect(),
        body: request.body.into(),
        signature: request.signature.into(),
    })
}

/// The plaintext of a sealed response.
#[napi]
pub fn encode_response(
    status: u32,
    headers: Vec<Vec<String>>,
    body: Buffer,
    signature: Buffer,
) -> napi::Result<Buffer> {
    let headers = headers
        .into_iter()
        .map(|pair| match <[String; 2]>::try_from(pair) {
            Ok([name, value]) => Ok((name, value)),
            Err(_) => Err(fail(ProtocolError::new(
                "invalid-encoding",
                "a header is a name and a value",
            ))),
        })
        .collect::<napi::Result<_>>()?;
    let status = u16::try_from(status)
        .map_err(|_| fail(ProtocolError::new("invalid-encoding", "invalid status")))?;
    envelope::encode_response(&envelope::SealedResponse {
        status,
        headers,
        body: body.to_vec(),
        signature: signature.to_vec(),
    })
    .map(Buffer::from)
    .map_err(fail)
}

/// What a new account's identity key signs at registration.
#[napi]
pub fn registration_proof_message(
    h: Buffer,
    user_id: Buffer,
    username: String,
    identity_public: Buffer,
) -> napi::Result<Buffer> {
    accounts::registration_proof_message(&h, &user_id, &username, &identity_public)
        .map(Buffer::from)
        .map_err(fail)
}

/// The binder that ties an OPAQUE login to its channel.
#[napi]
pub fn login_binder(session_key: Buffer, h: Buffer, sid: Buffer) -> napi::Result<Buffer> {
    accounts::login_binder(&session_key, &h, &sid)
        .map(|binder| binder.to_vec().into())
        .map_err(fail)
}

/// Whether the identity key signed this certificate.
#[napi]
pub fn verify_certificate(identity_public: Buffer, certificate: Buffer, signature: Buffer) -> bool {
    accounts::verify_certificate(&identity_public, &certificate, &signature)
}

/// The bytes a request signature in the channel covers.
#[napi]
#[allow(clippy::too_many_arguments)]
pub fn request_message(
    h: Buffer,
    sid: Buffer,
    n: BigInt,
    method: String,
    path: String,
    content_type: String,
    body: Buffer,
) -> napi::Result<Buffer> {
    accounts::request_message(&accounts::SignedRequestParts {
        h: &h,
        sid: &sid,
        n: counter(n)?,
        method: &method,
        path: &path,
        content_type: &content_type,
        body: &body,
    })
    .map(Buffer::from)
    .map_err(fail)
}

/// Strict Ed25519 verification.
#[napi]
pub fn ed25519_verify(signature: Buffer, message: Buffer, public_key: Buffer) -> bool {
    accounts::ed25519_verify(&signature, &message, &public_key)
}

/// Sign a message with an Ed25519 seed.
#[napi]
pub fn ed25519_sign(message: Buffer, seed: Buffer) -> napi::Result<Buffer> {
    accounts::ed25519_sign(&message, &seed)
        .map(|signature| signature.to_vec().into())
        .map_err(fail)
}

/// The text a bearer request signature covers.
#[napi]
pub fn signing_message(
    method: String,
    path: String,
    session_id: String,
    timestamp: String,
    nonce: String,
    body: Buffer,
) -> Buffer {
    bearer::signing_message(&bearer::SigningParts {
        method: &method,
        path: &path,
        session_id: &session_id,
        timestamp: &timestamp,
        nonce: &nonce,
        body: &body,
    })
    .into()
}

/// The counters a channel has accepted.
#[napi]
pub struct ReplayWindow {
    inner: replay::ReplayWindow,
}

#[napi]
impl ReplayWindow {
    /// An empty window.
    #[napi(constructor)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            inner: replay::ReplayWindow::new(),
        }
    }

    /// Whether a counter is new and inside the window.
    #[napi]
    pub fn fresh(&self, n: BigInt) -> bool {
        match counter(n) {
            Ok(n) => self.inner.fresh(n),
            Err(_) => false,
        }
    }

    /// Record a counter as used.
    #[napi]
    pub fn accept(&mut self, n: BigInt) -> napi::Result<()> {
        self.inner.accept(counter(n)?);
        Ok(())
    }
}

/// Where `schemaLoad` reads schemas from.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadArgs {
    targets: Vec<String>,
    system_root: String,
    package_root: String,
    cwd: String,
}

fn json_error(error: serde_json::Error) -> napi::Error {
    napi::Error::from_reason(format!("invalid input: {error}"))
}

/// Load schema files (`loadSchemas`); arguments and result are JSON text.
#[napi]
pub fn schema_load(args: String) -> napi::Result<String> {
    let args: LoadArgs = serde_json::from_str(&args).map_err(json_error)?;
    let loaded = srs_schema::load_schemas(&srs_schema::LoadOptions {
        targets: args.targets.into_iter().map(Into::into).collect(),
        system_root: args.system_root.into(),
        package_root: args.package_root.into(),
        cwd: args.cwd.into(),
    })
    .map_err(napi::Error::from_reason)?;
    serde_json::to_string(&loaded).map_err(json_error)
}

/// Build loaded schemas (`buildSchema`); argument and result are JSON text.
#[napi]
pub fn schema_build(loaded: String) -> napi::Result<String> {
    let loaded: Vec<srs_schema::types::LoadedSchema> =
        serde_json::from_str(&loaded).map_err(json_error)?;
    let built = srs_schema::build_schema(&loaded).map_err(napi::Error::from_reason)?;
    serde_json::to_string(&built).map_err(json_error)
}

/// The migration from a recorded state to a built schema: JSON text of
/// `{ statements, state }`.
#[napi]
pub fn schema_migration(built: String, recorded: String) -> napi::Result<String> {
    let built: srs_schema::types::BuiltSchema = serde_json::from_str(&built).map_err(json_error)?;
    let recorded: srs_schema::migration::ObjectState =
        serde_json::from_str(&recorded).map_err(json_error)?;
    let wanted = srs_schema::database_objects(&built);
    let statements =
        srs_schema::plan_migration(&wanted, &recorded).map_err(napi::Error::from_reason)?;
    let state = srs_schema::state_of(&wanted);
    serde_json::to_string(&serde_json::json!({ "statements": statements, "state": state }))
        .map_err(json_error)
}

/// The resources of a built schema, for the query compiler and access
/// decisions (`crates/srs-query`). Arguments and results are JSON text.
#[napi]
pub struct NativeRegistry {
    registry: srs_query::registry::Registry,
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> napi::Result<T> {
    serde_json::from_str(text).map_err(json_error)
}

fn text_of<T: serde::Serialize>(value: &T) -> napi::Result<String> {
    serde_json::to_string(value).map_err(json_error)
}

#[derive(serde::Deserialize)]
struct SelectionArgs {
    fields: indexmap::IndexMap<String, indexmap::IndexSet<String>>,
    include: Vec<String>,
}

#[napi]
impl NativeRegistry {
    /// The registry of a built schema, given as JSON text.
    #[napi(constructor)]
    pub fn new(built: String) -> napi::Result<Self> {
        let built: srs_schema::types::BuiltSchema = parse(&built)?;
        let registry =
            srs_query::registry::build_registry(&built).map_err(napi::Error::from_reason)?;
        Ok(Self { registry })
    }

    fn resource(&self, resource_type: &str) -> napi::Result<&srs_query::registry::ResourceMeta> {
        self.registry.get(resource_type).ok_or_else(|| {
            napi::Error::from_reason(format!("unknown resource \"{resource_type}\""))
        })
    }

    /// `parseListQuery`: `{ "query": … }` or `{ "error": { detail, parameter } }`.
    #[napi]
    pub fn parse_list_query(&self, resource_type: String, params: String) -> napi::Result<String> {
        let params: Vec<(String, String)> = parse(&params)?;
        let resource = self.resource(&resource_type)?;
        match srs_query::query::parse_list_query(&params, resource, &self.registry) {
            Ok(query) => text_of(&serde_json::json!({ "query": query })),
            Err(error) => text_of(&serde_json::json!({ "error": error })),
        }
    }

    /// The statements of `listRows`: `{ "statements": { count, rows } }` or
    /// `{ "error": { detail, parameter } }`. `hop_scopes` holds the read scope
    /// of each filter hop, keyed `type|alias`.
    #[napi]
    pub fn list_statements(
        &self,
        resource_type: String,
        query: String,
        scopes: String,
        hop_scopes: String,
    ) -> napi::Result<String> {
        let resource = self.resource(&resource_type)?;
        let query: srs_query::query::ListQuery = parse(&query)?;
        let scopes: Vec<srs_query::params::Scope> = parse(&scopes)?;
        let hop_scopes: std::collections::HashMap<String, srs_query::params::Scope> =
            parse(&hop_scopes)?;
        let scope_for = |target: &srs_query::registry::ResourceMeta, alias: &str| {
            hop_scopes
                .get(&format!("{}|{alias}", target.resource_type))
                .cloned()
                .unwrap_or_else(srs_query::params::Scope::never)
        };
        match srs_query::read::list_statements(&self.registry, resource, &query, scopes, &scope_for)
        {
            Ok(statements) => text_of(&serde_json::json!({ "statements": statements })),
            Err(srs_query::read::ReadError::BadRequest(error)) => {
                text_of(&serde_json::json!({ "error": error }))
            }
            Err(srs_query::read::ReadError::Engine(message)) => {
                Err(napi::Error::from_reason(message))
            }
        }
    }

    /// The statement of `readRow`; `selection` is `{ fields, include }` JSON or empty.
    #[napi]
    pub fn read_row_statement(
        &self,
        resource_type: String,
        selection: String,
        id: String,
        scope: String,
    ) -> napi::Result<String> {
        let resource = self.resource(&resource_type)?;
        let selection: Option<SelectionArgs> = if selection.is_empty() {
            None
        } else {
            Some(parse(&selection)?)
        };
        let selection = selection.as_ref().map(|x| srs_query::read::Selection {
            fields: &x.fields,
            include: &x.include,
        });
        let statement = srs_query::read::read_row_statement(
            &self.registry,
            resource,
            selection.as_ref(),
            &id,
            parse(&scope)?,
        )
        .map_err(napi::Error::from_reason)?;
        text_of(&statement)
    }

    /// The statements of `readRowsByIds`.
    #[napi]
    pub fn read_rows_statements(
        &self,
        resource_type: String,
        selection: String,
        ids: String,
        scope: String,
    ) -> napi::Result<String> {
        let resource = self.resource(&resource_type)?;
        let selection: SelectionArgs = parse(&selection)?;
        let ids: Vec<String> = parse(&ids)?;
        let selection = srs_query::read::Selection {
            fields: &selection.fields,
            include: &selection.include,
        };
        let statements = srs_query::read::read_rows_statements(
            &self.registry,
            resource,
            &selection,
            &ids,
            parse(&scope)?,
        )
        .map_err(napi::Error::from_reason)?;
        text_of(&statements)
    }

    /// `readScope`.
    #[napi]
    pub fn read_scope(
        &self,
        viewer: String,
        resource_type: String,
        alias: String,
    ) -> napi::Result<String> {
        let resource = self.resource(&resource_type)?;
        let alias = if alias.is_empty() {
            resource.view.clone()
        } else {
            alias
        };
        text_of(&srs_query::scope::read_scope(
            &parse(&viewer)?,
            resource,
            &self.registry,
            &alias,
            0,
        ))
    }

    /// `writeScope`.
    #[napi]
    pub fn write_scope(&self, viewer: String, resource_type: String) -> napi::Result<String> {
        text_of(&srs_query::scope::write_scope(
            &parse(&viewer)?,
            self.resource(&resource_type)?,
        ))
    }

    /// `deleteScope`.
    #[napi]
    pub fn delete_scope(&self, viewer: String, resource_type: String) -> napi::Result<String> {
        text_of(&srs_query::scope::delete_scope(
            &parse(&viewer)?,
            self.resource(&resource_type)?,
        ))
    }

    /// `granted`.
    #[napi]
    pub fn granted(
        &self,
        viewer: String,
        resource_type: String,
        operation: String,
    ) -> napi::Result<bool> {
        Ok(srs_query::scope::granted(
            &parse(&viewer)?,
            self.resource(&resource_type)?,
            &operation,
        ))
    }

    /// `quickRead`: 1 readable, 0 not, -1 only the database can tell.
    #[napi]
    pub fn quick_read(
        &self,
        viewer: String,
        resource_type: String,
        row: String,
    ) -> napi::Result<i32> {
        let row: serde_json::Map<String, serde_json::Value> = parse(&row)?;
        Ok(
            match srs_query::scope::quick_read(
                &parse(&viewer)?,
                self.resource(&resource_type)?,
                &row,
            ) {
                Some(true) => 1,
                Some(false) => 0,
                None => -1,
            },
        )
    }
}

/// `parseIsoTime`: milliseconds since the epoch, or `NaN`.
#[napi]
pub fn iso_time(text: String) -> f64 {
    srs_schema::js::date_parse(&text).map_or(f64::NAN, |x| x as f64)
}

enum Backend {
    Embedded(srs_store::embedded::Embedded),
    Remote(srs_store::remote::Remote),
}

/// A database opened through Rust (`crates/srs-store`): the embedded Turso
/// file, or a remote Turso database. One statement runs at a time.
#[napi]
pub struct NativeStore {
    backend: std::sync::Arc<Backend>,
}

/// A value as a statement gives it: null, a number, text or bytes.
pub type StoreValue =
    napi::bindgen_prelude::Either4<napi::bindgen_prelude::Null, f64, String, Buffer>;

/// A parameter: null, a number, a big integer, text or bytes.
pub type StoreParam =
    napi::bindgen_prelude::Either5<napi::bindgen_prelude::Null, f64, BigInt, String, Buffer>;

/// What a statement gave back.
#[napi(object)]
pub struct StoreOutcome {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<StoreValue>>,
    pub changes: f64,
    pub last_insert_rowid: f64,
}

fn store_error(error: srs_store::StoreError) -> napi::Error {
    napi::Error::from_reason(error.message)
}

/// Parameters as the engine binds them. `safe_integers_only` is the remote
/// rule: only safe integers bind as integers; the embedded rule takes every
/// whole number that fits.
fn bind(params: Vec<StoreParam>, safe_integers_only: bool) -> Vec<srs_store::Value> {
    use napi::bindgen_prelude::Either5;
    params
        .into_iter()
        .map(|param| match param {
            Either5::A(_) => srs_store::Value::Null,
            Either5::B(n) => {
                let limit = if safe_integers_only {
                    9_007_199_254_740_991.0
                } else {
                    9.223_372_036_854_775e18
                };
                if n.fract() == 0.0 && n.abs() <= limit {
                    srs_store::Value::Integer(n as i64)
                } else {
                    srs_store::Value::Real(n)
                }
            }
            Either5::C(big) => srs_store::Value::Integer(big.get_i64().0),
            Either5::D(text) => srs_store::Value::Text(text),
            Either5::E(bytes) => srs_store::Value::Blob(bytes.to_vec()),
        })
        .collect()
}

fn outcome(result: srs_store::Outcome) -> StoreOutcome {
    use napi::bindgen_prelude::Either4;
    StoreOutcome {
        columns: result.columns,
        rows: result
            .rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|value| match value {
                        srs_store::Value::Null => Either4::A(napi::bindgen_prelude::Null),
                        srs_store::Value::Integer(i) => Either4::B(i as f64),
                        srs_store::Value::Real(f) => Either4::B(f),
                        srs_store::Value::Text(s) => Either4::C(s),
                        srs_store::Value::Blob(b) => Either4::D(b.into()),
                    })
                    .collect()
            })
            .collect(),
        changes: result.changes as f64,
        last_insert_rowid: result.last_insert_rowid as f64,
    }
}

/// Open the embedded database file at `path`.
#[napi]
pub async fn open_embedded_store(path: String) -> napi::Result<NativeStore> {
    let embedded = srs_store::embedded::Embedded::open(&path)
        .await
        .map_err(store_error)?;
    Ok(NativeStore {
        backend: std::sync::Arc::new(Backend::Embedded(embedded)),
    })
}

/// A connection to a remote Turso database.
#[napi]
pub fn open_remote_store(url: String, token: Option<String>) -> NativeStore {
    NativeStore {
        backend: std::sync::Arc::new(Backend::Remote(srs_store::remote::Remote::new(&url, token))),
    }
}

#[napi]
impl NativeStore {
    /// Run one statement, reading every row it gives.
    #[napi]
    pub async fn query(&self, sql: String, params: Vec<StoreParam>) -> napi::Result<StoreOutcome> {
        let backend = self.backend.clone();
        match backend.as_ref() {
            Backend::Embedded(db) => db.query(&sql, bind(params, false)).await,
            Backend::Remote(db) => db.query(&sql, bind(params, true)).await,
        }
        .map(outcome)
        .map_err(store_error)
    }

    /// Run SQL that may hold several statements.
    #[napi]
    pub async fn exec(&self, sql: String) -> napi::Result<()> {
        let backend = self.backend.clone();
        match backend.as_ref() {
            Backend::Embedded(db) => db.exec(&sql).await,
            Backend::Remote(db) => db.exec(&sql).await,
        }
        .map_err(store_error)
    }

    /// Close the connection.
    #[napi]
    pub async fn close(&self) -> napi::Result<()> {
        let backend = self.backend.clone();
        match backend.as_ref() {
            Backend::Embedded(db) => {
                db.close().await;
                Ok(())
            }
            Backend::Remote(db) => db.close().await,
        }
        .map_err(store_error)
    }
}
