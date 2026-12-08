//! Runs the protocol conformance cases in `conformance/protocol/` against
//! the Rust implementation, the same files `spec/conformance.test.ts` runs
//! against TypeScript. Every case must run and pass.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use srs_protocol::accounts::{
    ed25519_public_key, ed25519_sign, ed25519_verify, login_binder, registration_proof_message,
    request_message, sign_certificate, unwrap_identity, verify_certificate, wrap_identity,
    SignedRequestParts,
};
use srs_protocol::bearer::{signing_message, SigningParts};
use srs_protocol::encoding::{
    decode_certificate, encode_certificate, length_prefixed, Certificate,
};
use srs_protocol::envelope::{
    decode_request, decode_response, encode_request, encode_response, open, parse_envelope, seal,
    SealedRequest, SealedResponse,
};
use srs_protocol::noise::{encrypt_with_nonce, Initiator, KeyPair, Responder};
use srs_protocol::server_keys::{
    check_fingerprint, check_transition, prologue, server_keys_from_secret, transition_message,
    PublicServerKeys,
};
use srs_protocol::ProtocolError;

type Outcome = Result<Value, ProtocolError>;

fn bytes(value: &Value) -> Vec<u8> {
    hex::decode(value.as_str().expect("a hex string")).expect("valid hex")
}

fn number(value: &Value) -> u64 {
    value.as_u64().expect("a whole number")
}

fn key(value: &Value) -> [u8; 32] {
    bytes(value).try_into().expect("a 32-byte key")
}

fn pair(value: &Value) -> KeyPair {
    KeyPair::from_private(key(value))
}

fn mismatch(what: &str) -> ProtocolError {
    ProtocolError::new("mismatch", what.to_owned())
}

/// Both sides of a handshake with fixed keys, then transport messages
/// alternating from client and server, as `noise.nk.run` in TypeScript.
fn nk_run(input: &Value) -> Outcome {
    let prologue = bytes(&input["prologue"]);
    let static_key = pair(&input["responderStatic"]);
    let mut client = Initiator::new(
        &prologue,
        &static_key.public_key,
        Some(pair(&input["initiatorEphemeral"])),
    )?;
    let mut server = Responder::new(
        &prologue,
        static_key,
        Some(pair(&input["responderEphemeral"])),
    )?;
    let payloads: Vec<Vec<u8>> = input["payloads"]
        .as_array()
        .unwrap()
        .iter()
        .map(bytes)
        .collect();
    let m1 = client.write_message_1(&payloads[0])?;
    if server.read_message_1(&m1)? != payloads[0] {
        return Err(mismatch("message 1 payload"));
    }
    let (m2, written) = server.write_message_2(&payloads[1])?;
    let (payload, read) = client.read_message_2(&m2)?;
    if payload != payloads[1] {
        return Err(mismatch("message 2 payload"));
    }
    if read.handshake_hash != written.handshake_hash {
        return Err(mismatch("handshake hashes differ"));
    }
    let mut messages = vec![hex::encode(&m1), hex::encode(&m2)];
    let mut n = [0u64, 0];
    for (index, payload) in payloads[2..].iter().enumerate() {
        let side = index % 2;
        let key = if side == 0 {
            &read.initiator_to_responder
        } else {
            &read.responder_to_initiator
        };
        messages.push(hex::encode(encrypt_with_nonce(key, n[side], &[], payload)?));
        n[side] += 1;
    }
    Ok(json!({ "messages": messages, "handshakeHash": hex::encode(read.handshake_hash) }))
}

fn headers(value: &Value) -> Vec<(String, String)> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                pair[0].as_str().unwrap().to_owned(),
                pair[1].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn header_json(headers: Vec<(String, String)>) -> Value {
    headers
        .into_iter()
        .map(|(name, value)| json!([name, value]))
        .collect()
}

fn counter(value: &Value) -> u64 {
    value.as_str().unwrap().parse().expect("a 64-bit counter")
}

fn text<'a>(input: &'a Value, name: &str) -> &'a str {
    input[name].as_str().unwrap()
}

fn certificate(input: &Value) -> Certificate {
    Certificate {
        user_id: bytes(&input["userId"]),
        login_id: bytes(&input["loginId"]),
        sid: bytes(&input["sid"]),
        h: bytes(&input["h"]),
        session_public: bytes(&input["sessionPublic"]),
        issued_at: number(&input["issuedAt"]),
        expires_at: number(&input["expiresAt"]),
    }
}

fn request_parts<'a>(
    input: &'a Value,
    h: &'a [u8],
    sid: &'a [u8],
    body: &'a [u8],
) -> SignedRequestParts<'a> {
    SignedRequestParts {
        h,
        sid,
        n: counter(&input["n"]),
        method: text(input, "method"),
        path: text(input, "path"),
        content_type: text(input, "contentType"),
        body,
    }
}

fn accounts(operation: &str, input: &Value) -> Option<Outcome> {
    let (h, sid, body) = (
        input.get("h").map(bytes).unwrap_or_default(),
        input.get("sid").map(bytes).unwrap_or_default(),
        input.get("body").map(bytes).unwrap_or_default(),
    );
    Some(match operation {
        "accounts.registration-proof" => (|| {
            let seed = bytes(&input["identitySeed"]);
            let message = registration_proof_message(&h, &bytes(&input["userId"]), text(input, "username"), &ed25519_public_key(&seed)?)?;
            let signature = ed25519_sign(&message, &seed)?;
            Ok(json!({ "message": hex::encode(message), "signature": hex::encode(signature) }))
        })(),
        "accounts.binder" => login_binder(&bytes(&input["sessionKey"]), &h, &sid).map(|b| hex_out(b.to_vec())),
        "accounts.wrap" => (|| {
            let seed = bytes(&input["identitySeed"]);
            wrap_identity(&bytes(&input["exportKey"]), &bytes(&input["userId"]), &ed25519_public_key(&seed)?, &seed, &bytes(&input["nonce"])).map(hex_out)
        })(),
        "accounts.unwrap" => unwrap_identity(
            &bytes(&input["exportKey"]),
            &bytes(&input["userId"]),
            &bytes(&input["identityPublic"]),
            &bytes(&input["wrapped"]),
        )
        .map(|key| hex_out(key.to_vec())),
        "accounts.sign-certificate" => sign_certificate(&bytes(&input["identitySeed"]), &certificate(input))
            .map(|(cert, signature)| json!({ "certificate": hex::encode(cert), "signature": hex::encode(signature) })),
        "accounts.verify-certificate" => Ok(Value::Bool(verify_certificate(
            &bytes(&input["identityPublic"]),
            &bytes(&input["certificate"]),
            &bytes(&input["signature"]),
        ))),
        "accounts.sign-request" => (|| {
            let message = request_message(&request_parts(input, &h, &sid, &body))?;
            let signature = ed25519_sign(&message, &bytes(&input["sessionSeed"]))?;
            Ok(json!({ "message": hex::encode(message), "signature": hex::encode(signature) }))
        })(),
        "accounts.verify-request" => request_message(&request_parts(input, &h, &sid, &body)).map(|message| {
            Value::Bool(ed25519_verify(&bytes(&input["signature"]), &message, &bytes(&input["sessionPublic"])))
        }),
        "bearer.signing-message" => Ok(hex_out(signing_message(&SigningParts {
            method: text(input, "method"),
            path: text(input, "path"),
            session_id: text(input, "sessionId"),
            timestamp: text(input, "timestamp"),
            nonce: text(input, "nonce"),
            body: &body,
        }))),
        "bearer.sign" => ed25519_sign(&bytes(&input["message"]), &bytes(&input["seed"])).map(|s| hex_out(s.to_vec())),
        _ => return None,
    })
}

fn hex_out(bytes: Vec<u8>) -> Value {
    Value::String(hex::encode(bytes))
}

fn keys(input: &Value, x: &str, ed: &str) -> PublicServerKeys {
    PublicServerKeys {
        x25519: bytes(&input[x]),
        ed25519: bytes(&input[ed]),
    }
}

/// The Rust implementation of an operation, or `None` when it is not built yet.
fn run(operation: &str, input: &Value) -> Option<Outcome> {
    Some(match operation {
        "encoding.length-prefixed" => {
            let fields: Vec<Vec<u8>> = input["fields"]
                .as_array()
                .unwrap()
                .iter()
                .map(bytes)
                .collect();
            length_prefixed(&fields).map(hex_out)
        }
        "encoding.u64be" => {
            let text = input["value"].as_str().unwrap();
            text.parse::<u64>()
                .map(|value| hex_out(value.to_be_bytes().to_vec()))
                .map_err(|_| {
                    ProtocolError::new("out-of-range", format!("{text} does not fit in 64 bits"))
                })
        }
        "encoding.certificate" => encode_certificate(&Certificate {
            user_id: bytes(&input["userId"]),
            login_id: bytes(&input["loginId"]),
            sid: bytes(&input["sid"]),
            h: bytes(&input["h"]),
            session_public: bytes(&input["sessionPublic"]),
            issued_at: number(&input["issuedAt"]),
            expires_at: number(&input["expiresAt"]),
        })
        .map(hex_out),
        "encoding.certificate.decode" => decode_certificate(&bytes(&input["bytes"])).map(|cert| {
            json!({
                "userId": hex::encode(cert.user_id),
                "loginId": hex::encode(cert.login_id),
                "sid": hex::encode(cert.sid),
                "h": hex::encode(cert.h),
                "sessionPublic": hex::encode(cert.session_public),
                "issuedAt": cert.issued_at,
                "expiresAt": cert.expires_at,
            })
        }),
        "server-keys.derive" => server_keys_from_secret(&bytes(&input["secret"])).map(|keys| {
            json!({
                "x25519": hex::encode(keys.public.x25519),
                "ed25519": hex::encode(keys.public.ed25519),
                "fingerprint": keys.fingerprint,
            })
        }),
        "server-keys.check" => check_fingerprint(
            &keys(input, "x25519", "ed25519"),
            input["pinned"].as_str().unwrap(),
        )
        .map(|()| Value::Bool(true)),
        "server-keys.transition-message" => transition_message(
            &keys(input, "previousX25519", "previousEd25519"),
            &keys(input, "nextX25519", "nextEd25519"),
            number(&input["stopAt"]),
        )
        .map(hex_out),
        "server-keys.transition-check" => check_transition(
            &keys(input, "previousX25519", "previousEd25519"),
            &keys(input, "nextX25519", "nextEd25519"),
            number(&input["stopAt"]),
            &bytes(&input["signature"]),
        )
        .map(|()| Value::Bool(true)),
        "noise.nk.run" => nk_run(input),
        "noise.srs-prologue" => prologue(&keys(input, "x25519", "ed25519")).map(hex_out),
        "noise.nk.initiator-read" => (|| {
            let mut client = Initiator::new(
                &bytes(&input["prologue"]),
                &bytes(&input["responderStaticPublic"]),
                Some(pair(&input["initiatorEphemeral"])),
            )?;
            client.write_message_1(&[])?;
            Ok(hex_out(
                client.read_message_2(&bytes(&input["message2"]))?.0,
            ))
        })(),
        "noise.nk.responder-read" => (|| {
            let mut server = Responder::new(
                &bytes(&input["prologue"]),
                pair(&input["responderStatic"]),
                None,
            )?;
            Ok(hex_out(server.read_message_1(&bytes(&input["message1"]))?))
        })(),
        "noise.encrypt" => {
            let text = input["nonce"].as_str().unwrap();
            match text.parse::<u64>() {
                Ok(n) => encrypt_with_nonce(
                    &key(&input["key"]),
                    n,
                    &bytes(&input["ad"]),
                    &bytes(&input["plaintext"]),
                )
                .map(hex_out),
                Err(_) => Err(ProtocolError::new(
                    "nonce-exhausted",
                    "cipher nonce out of range",
                )),
            }
        }
        "envelope.encode-request" => encode_request(&SealedRequest {
            method: input["method"].as_str().unwrap().to_owned(),
            path: input["path"].as_str().unwrap().to_owned(),
            headers: headers(&input["headers"]),
            body: bytes(&input["body"]),
            signature: bytes(&input["signature"]),
        })
        .map(hex_out),
        "envelope.encode-response" => encode_response(&SealedResponse {
            status: input["status"].as_u64().unwrap() as u16,
            headers: headers(&input["headers"]),
            body: bytes(&input["body"]),
            signature: bytes(&input["signature"]),
        })
        .map(hex_out),
        "envelope.seal" => seal(&key(&input["key"]), &bytes(&input["sid"]), counter(&input["n"]), &bytes(&input["plaintext"])).map(hex_out),
        "envelope.decode-request" => decode_request(&bytes(&input["plaintext"])).map(|request| {
            json!({ "method": request.method, "path": request.path, "headers": header_json(request.headers) })
        }),
        "envelope.open" => (|| {
            let parsed = parse_envelope(&bytes(&input["envelope"]))?;
            open(&key(&input["key"]), &parsed.sid, parsed.n, &parsed.ciphertext).map(hex_out)
        })(),
        "envelope.decode-response" => decode_response(&bytes(&input["plaintext"])).map(|response| {
            json!({ "status": response.status, "headers": header_json(response.headers) })
        }),
        _ => return accounts(operation, input),
    })
}

fn cases(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            cases(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            out.push(path);
        }
    }
}

/// Why a case failed, or `None` when it passed.
fn check(case: &Value, outcome: Outcome) -> Option<String> {
    match (outcome, case.get("error").and_then(Value::as_str)) {
        (Ok(actual), None) if actual == case["output"] => None,
        (Ok(actual), None) => Some(format!("expected {}, got {actual}", case["output"])),
        (Ok(_), Some(code)) => Some(format!("expected error \"{code}\", got a result")),
        (Err(error), Some(code)) if error.code == code => None,
        (Err(error), Some(code)) => {
            Some(format!("expected error \"{code}\", got \"{}\"", error.code))
        }
        (Err(error), None) => Some(format!("unexpected error: {error}")),
    }
}

#[test]
fn protocol_suite() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/protocol");
    let mut files = Vec::new();
    cases(&root, &mut files);
    let (mut passed, mut failures, mut not_built) = (0, Vec::new(), Vec::new());
    for file in &files {
        let case: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        let operation = case["operation"].as_str().unwrap();
        match run(operation, &case["input"]) {
            None => not_built.push(operation.to_owned()),
            Some(outcome) => match check(&case, outcome) {
                None => passed += 1,
                Some(why) => failures.push(format!("{name}: {why}")),
            },
        }
    }
    not_built.sort();
    not_built.dedup();
    println!("{passed} of {} protocol cases pass", files.len());
    assert!(
        failures.is_empty(),
        "failing cases:\n{}",
        failures.join("\n")
    );
    assert!(
        not_built.is_empty(),
        "operations not built in Rust: {}",
        not_built.join(", ")
    );
    assert_eq!(passed, files.len());
}
