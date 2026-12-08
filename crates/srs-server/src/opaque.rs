//! OPAQUE on the server, exactly as `@serenity-kit/opaque` 1.1.0 does it:
//! `opaque-ke` 4 with Ristretto255, triple Diffie-Hellman over SHA-512, and
//! every value as unpadded base64url. Key stretching (Argon2id) runs on the
//! client; the server never sees a password.

use argon2::Argon2;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use base64::Engine;
use opaque_ke::ciphersuite::CipherSuite;
use opaque_ke::errors::InternalError;
use opaque_ke::generic_array::{ArrayLength, GenericArray};
use opaque_ke::ksf::Ksf;
use opaque_ke::{
    CredentialFinalization, CredentialRequest, Identifiers, RegistrationRequest, ServerLogin,
    ServerLoginParameters, ServerRegistration, ServerSetup,
};
use rand::rngs::OsRng;

/// The client's key stretching, which the cipher suite names but the server never runs.
#[derive(Default)]
pub struct ClientKsf {
    argon: Argon2<'static>,
}

impl Ksf for ClientKsf {
    fn hash<L: ArrayLength<u8>>(
        &self,
        input: GenericArray<u8, L>,
    ) -> Result<GenericArray<u8, L>, InternalError> {
        let mut output = GenericArray::default();
        self.argon
            .hash_password_into(&input, &[0; argon2::RECOMMENDED_SALT_LEN], &mut output)
            .map_err(|_| InternalError::KsfError)?;
        Ok(output)
    }
}

/// The cipher suite `@serenity-kit/opaque` uses.
pub struct Suite;

impl CipherSuite for Suite {
    type OprfCs = opaque_ke::Ristretto255;
    type KeyExchange = opaque_ke::TripleDh<opaque_ke::Ristretto255, sha2::Sha512>;
    type Ksf = ClientKsf;
}

fn decode(name: &str, text: &str) -> Result<Vec<u8>, String> {
    BASE64
        .decode(text)
        .map_err(|e| format!("base64 decoding failed at \"{name}\"; {e}"))
}

fn protocol(context: &str) -> impl Fn(opaque_ke::errors::ProtocolError) -> String + '_ {
    move |e| format!("opaque protocol error at \"{context}\"; {e:?}")
}

/// A new server setup, as `opaque.server.createSetup()` makes it.
pub fn create_setup() -> String {
    BASE64.encode(ServerSetup::<Suite>::new(&mut OsRng).serialize())
}

/// A server setup from its text.
pub fn parse_setup(text: &str) -> Result<ServerSetup<Suite>, String> {
    ServerSetup::<Suite>::deserialize(&decode("serverSetup", text)?)
        .map_err(protocol("deserialize serverSetup"))
}

/// `opaque.server.createRegistrationResponse`.
pub fn registration_response(
    setup: &ServerSetup<Suite>,
    user: &str,
    request: &str,
) -> Result<String, String> {
    let request = RegistrationRequest::deserialize(&decode("registrationRequest", request)?)
        .map_err(protocol("deserialize registrationRequest"))?;
    let started = ServerRegistration::<Suite>::start(setup, request, user.as_bytes())
        .map_err(protocol("start server registration"))?;
    Ok(BASE64.encode(started.message.serialize()))
}

/// `opaque.server.startLogin`: the login state to keep and the response to send.
pub fn start_login(
    setup: &ServerSetup<Suite>,
    user: &str,
    record: Option<&str>,
    request: &str,
) -> Result<(String, String), String> {
    let record = match record {
        Some(text) => Some(
            ServerRegistration::<Suite>::deserialize(&decode("registrationRecord", text)?)
                .map_err(protocol("deserialize registrationRecord"))?,
        ),
        None => None,
    };
    let request = CredentialRequest::deserialize(&decode("startLoginRequest", request)?)
        .map_err(protocol("deserialize startLoginRequest"))?;
    let parameters = ServerLoginParameters {
        identifiers: Identifiers {
            client: None,
            server: None,
        },
        context: None,
    };
    let started = ServerLogin::start(
        &mut OsRng,
        setup,
        record,
        request,
        user.as_bytes(),
        parameters,
    )
    .map_err(protocol("start server login"))?;
    Ok((
        BASE64.encode(started.state.serialize()),
        BASE64.encode(started.message.serialize()),
    ))
}

/// `opaque.server.finishLogin`: the session key.
pub fn finish_login(state: &str, request: &str) -> Result<Vec<u8>, String> {
    let state = ServerLogin::<Suite>::deserialize(&decode("serverLoginState", state)?)
        .map_err(protocol("deserialize serverLoginState"))?;
    let finalization = CredentialFinalization::deserialize(&decode("finishLoginRequest", request)?)
        .map_err(protocol("deserialize finishLoginRequest"))?;
    let parameters = ServerLoginParameters {
        identifiers: Identifiers {
            client: None,
            server: None,
        },
        context: None,
    };
    let finished = state
        .finish(finalization, parameters)
        .map_err(protocol("finish server login"))?;
    Ok(finished.session_key.to_vec())
}

/// A login request for a password nobody has, used to answer for unknown
/// users the same way as for known ones (`opaque.client.startLogin({ password: 'probe' })`).
pub fn probe_request() -> String {
    let started = opaque_ke::ClientLogin::<Suite>::start(&mut OsRng, b"probe")
        .expect("a client login starts");
    BASE64.encode(started.message.serialize())
}
