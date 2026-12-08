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
    CredentialFinalization, CredentialRequest, CredentialResponse, Identifiers,
    RegistrationRequest, ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
};
use rand::rngs::OsRng;

/// The client's key stretching: Argon2id with RFC 9106's parameters for
/// memory-constrained environments (3 passes, 64 MiB, 4 lanes) and a zero
/// salt, the default of `@serenity-kit/opaque`. Only the client runs it.
pub struct ClientKsf {
    argon: Argon2<'static>,
}

impl Default for ClientKsf {
    fn default() -> Self {
        let params = argon2::Params::new(1 << 16, 3, 4, None).expect("valid Argon2 parameters");
        Self {
            argon: Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params),
        }
    }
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

/// A client registration in progress.
pub struct ClientRegistrationState(opaque_ke::ClientRegistration<Suite>);

/// A client login in progress.
pub struct ClientLoginState(opaque_ke::ClientLogin<Suite>);

/// `opaque.client.startRegistration`: the state and the request to send.
pub fn client_start_registration(
    password: &str,
) -> Result<(ClientRegistrationState, String), String> {
    let started = opaque_ke::ClientRegistration::<Suite>::start(&mut OsRng, password.as_bytes())
        .map_err(protocol("start client registration"))?;
    Ok((
        ClientRegistrationState(started.state),
        BASE64.encode(started.message.serialize()),
    ))
}

/// `opaque.client.finishRegistration`: the registration record.
pub fn client_finish_registration(
    state: ClientRegistrationState,
    password: &str,
    response: &str,
) -> Result<String, String> {
    let response = opaque_ke::RegistrationResponse::<Suite>::deserialize(&decode(
        "registrationResponse",
        response,
    )?)
    .map_err(protocol("deserialize registrationResponse"))?;
    let ksf = ClientKsf::default();
    let finished = state
        .0
        .finish(
            &mut OsRng,
            password.as_bytes(),
            response,
            opaque_ke::ClientRegistrationFinishParameters::new(Identifiers::default(), Some(&ksf)),
        )
        .map_err(protocol("finish client registration"))?;
    Ok(BASE64.encode(finished.message.serialize()))
}

/// `opaque.client.startLogin`: the state and the request to send.
pub fn client_start_login(password: &str) -> Result<(ClientLoginState, String), String> {
    let started = opaque_ke::ClientLogin::<Suite>::start(&mut OsRng, password.as_bytes())
        .map_err(protocol("start client login"))?;
    Ok((
        ClientLoginState(started.state),
        BASE64.encode(started.message.serialize()),
    ))
}

/// `opaque.client.finishLogin`: the request that finishes the login, or
/// `None` when the password is wrong.
pub fn client_finish_login(
    state: ClientLoginState,
    password: &str,
    response: &str,
) -> Result<Option<String>, String> {
    let response = CredentialResponse::<Suite>::deserialize(&decode("loginResponse", response)?)
        .map_err(protocol("deserialize loginResponse"))?;
    let ksf = ClientKsf::default();
    let params =
        opaque_ke::ClientLoginFinishParameters::new(None, Identifiers::default(), Some(&ksf));
    Ok(state
        .0
        .finish(&mut OsRng, password.as_bytes(), response, params)
        .ok()
        .map(|finished| BASE64.encode(finished.message.serialize())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_registers_and_logs_in() {
        let setup = parse_setup(&create_setup()).unwrap();
        let (state, request) = client_start_registration("a long password").unwrap();
        let response = registration_response(&setup, "user", &request).unwrap();
        let record = client_finish_registration(state, "a long password", &response).unwrap();

        let (state, request) = client_start_login("a long password").unwrap();
        let (server, response) = start_login(&setup, "user", Some(&record), &request).unwrap();
        let finish = client_finish_login(state, "a long password", &response)
            .unwrap()
            .unwrap();
        assert_eq!(finish_login(&server, &finish).unwrap().len(), 64);

        let (state, request) = client_start_login("wrong password").unwrap();
        let (_, response) = start_login(&setup, "user", Some(&record), &request).unwrap();
        assert!(client_finish_login(state, "wrong password", &response)
            .unwrap()
            .is_none());
    }
}
