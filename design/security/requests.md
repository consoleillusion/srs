---
style: ste
summary: >
  How SRS signs requests: the signed message, the messages that have no
  signature, which signatures the server keeps, how anyone can verify a kept
  signature, signed responses, and signing in the bearer transport.
links: [transport, access-control, lifecycle#revocation]
---

# Signed requests

Status: **Implemented** for both transports in `src/auth/signing.ts` and
`src/protocol/envelope.ts`. The tests are `spec/signing.test.ts`,
`spec/noise-envelope.test.ts` and `spec/secure-accounts.test.ts`. The Rust
files are `crates/srs-server/src/bearer.rs`, `crates/srs-server/src/verify.rs`
and `crates/srs-protocol/src/accounts.rs`, and `spec/rust-server.test.ts`
checks them.

## Decision

Under `noise`, the session key signs every request after login. Then the
client encrypts the request. Encryption already proves to the server that a
request came through the channel. The signature adds proof for a third party.
The server holds the channel keys and can forge a channel message, but it
cannot forge a signature.

## Signed message

```text
"srs-req-v1" ‖ h ‖ sid ‖ n ‖ method ‖ path_with_query ‖ content_type ‖ SHA-256(body)
```

- A 4-byte big-endian length comes before each field.
- `n` is 8 bytes, big-endian.
- `content_type` is empty when the request has no content type.

The signature (64 bytes) is inside the encrypted envelope
([Transport](transport.md)), so the network cannot see it. The message
includes `h`, `sid` and `n`, so each signature applies to one message in one
channel. Nobody can replay it in another channel or at another position.

The server verifies the signature with the certified session key of the
channel, before the request goes to the application. A missing or invalid
signature returns `401`.

## Unsigned messages

The handshake, registration, login and resume messages come before the server
certifies a session key, so they have no signature. All of them except the
handshake go encrypted in the channel. OPAQUE and the certificate checks
authenticate them.

## Retention

A signature proves nothing later unless someone keeps it. The server keeps
these items in the `audit_log` row of the request:

- the signed message fields, the signature and the certificate id, for every
  write and for every operation in the resource's `x-access.signed`;
- also the request body, for those operations. Thus someone can show the
  signed content later. The request size limit sets the maximum body size.

The server verifies reads but does not keep them, unless `x-access.signed`
lists them. With `SRS_RETAIN_READS=true`, the server also keeps every signed
read.

The audit row holds `signature` (base64url), `certificate_id`,
`signed_message` (the exact signed bytes, base64url) and `body`. `audit_log`
is append-only ([Access control](../architecture/access-control.md)).

## Verifying a retained signature

Anyone who holds the database can check a retained signature without trust in
the server. `srs verify-signatures` checks every retained signature while the
server is stopped. It exits with a non-zero status if a check fails. For each
signature, it does these steps:

1. Rebuild the signed message from the retained fields and body.
2. Check the signature against the `session_public` of the certificate.
3. Check the certificate's signature against the user's identity public key.
4. Check that the identity key belongs to the user of the certificate.
5. Check that nobody revoked the identity key before the server accepted the
   certificate ([Revocation](lifecycle.md#revocation)).
6. Check that the signed message names the channel of the certificate.
7. Check that the body hash of the message matches the retained body.

## Responses

The channel encrypts and authenticates the responses. With
`SRS_SIGN_RESPONSES=true`, the server also signs
`"srs-res-v1" ‖ h ‖ sid ‖ n ‖ status ‖ SHA-256(body)` with its server signing
key. This gives the client proof of what the server returned.

## Bearer transport

In the bearer transport, each resource decides about signing:

- An operation in `x-access.signed` needs the `x-srs-timestamp`, `x-srs-nonce`
  and `x-srs-signature` headers.
- The client makes them with the session key whose public half it sent at
  login.
- The server stores the used nonces until they expire.

The session id is a bearer token. It goes in clear text, unless TLS protects
it. Thus this transport requires TLS.
