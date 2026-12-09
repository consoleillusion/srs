---
style: ste
summary: >
  How accounts work under the Noise transport: OPAQUE passwords, the identity
  key that only the password unlocks, the keys and routes, registration, login,
  session certificates, resuming a login, rate limits and storage.
links: [authentication, requests, transport#server-keys, lifecycle, transport, lifecycle#revocation]
---

# Accounts and login

Status: **Implemented** over the Noise transport in
`src/auth/channel-accounts.ts`, `src/protocol/accounts.ts` and
`src/client/secure.ts`. The Rust files are
`crates/srs-server/src/accounts.rs` and `crates/srs-protocol/src/accounts.rs`.
[Authentication routes](../requirements/authentication.md) gives the OPAQUE
flows of the bearer transport.

## Decision

OPAQUE (RFC 9807) handles passwords, through `@serenity-kit/opaque`. Each user
also has a long-term Ed25519 *identity key*. The server stores its private
half, encrypted under the OPAQUE export key. Thus only a person who knows the
password can unlock the key, on any device. The server can never use it.

OPAQUE alone authenticates a password. The identity key adds two things:

- accountability that a dishonest server cannot remove
  ([Signed requests](requests.md));
- the ability to resume after a restart without the password
  ([Resuming a login](accounts.md#resuming-a-login)).

## Keys

| **Key** | **Held by** | **Purpose** |
| --- | --- | --- |
| OPAQUE server setup | server, outside the database | OPAQUE server key; losing or changing it locks every user out. |
| Server key bundle | server, outside the database | Noise static key and server signing key ([Server keys](transport.md#server-keys)). |
| Identity key | user; stored wrapped on the server | Signs session certificates; the root of a user's signatures. |
| Wrap key | derived on the client, never stored | `HKDF-SHA256(export_key, info = "srs-identity-wrap-v1")`. |
| Session key | client memory, one per login | Ed25519 key that signs every request ([Signed requests](requests.md)). |

The wrapped identity key is
`XChaCha20-Poly1305(wrap_key, random 24-byte nonce, ad = user_id ‖ identity_public, identity_private)`.

## Routes

These routes exist only inside a Noise channel. Outside a channel, they answer
`404`. Bodies are plain JSON. Binary values are base64url.

| **Route** | **Step** |
| --- | --- |
| `POST /account/registration` | Start registration: `username`, optional `displayName`, `registrationRequest`. Answers `id`, `userId`, `registrationResponse`, `expiresAt`. |
| `PUT /account/registration/:id` | Finish registration: `registrationRecord`, `identityPublic`, `wrappedIdentity`, `proof`. Answers `userId`. |
| `POST /account/login` | Start login: `username`, `startLoginRequest`. Answers `id`, `loginResponse`, `expiresAt`. |
| `PUT /account/login/:id` | Finish login: `finishLoginRequest`, `binder`. Answers `loginId`, `userId`, `expiresAt`, `identityPublic`, `wrappedIdentity`. |
| `POST /account/session` | Authenticate the channel: `certificate`, `signature`. Used after login and to resume. Answers `certificateId`, `expiresAt`. |

[Account lifecycle](lifecycle.md) gives the lifecycle routes. The TypeScript
client for all of them is `createSecureClient` in `srs/client`.

## Registration

All the steps occur inside a channel ([Transport](transport.md)).

1. The client sends the lowercased username and an OPAQUE registration
   request.
2. The server chooses the id of the new user.
3. The server sends the user id, the registration response and a pending
   registration id.
4. The client completes OPAQUE, which gives the registration record and the
   export key.
5. The client generates the identity key.
6. The client derives the wrap key and wraps the identity key.
7. The client signs a proof of possession with the identity key.
8. The client sends the record, the identity public key, the wrapped key and
   the proof.
9. The server checks the proof.
10. The server consumes the pending registration and creates the user.
11. The server stores the record, the identity public key and the wrapped key.

The pending registration id expires in 10 minutes. The client needs the user
id at step 3, because the wrap and the proof include it. The proof is an
identity-key signature over
`"srs-register-v1" ‖ h ‖ user_id ‖ username ‖ identity_public`. Steps 10 and 11
occur in one transaction.

The proof stops a client from registering a public key that it does not hold.
The server consumes a pending registration one time only, so a second finish
fails.

## Login

1. The client sends the username and an OPAQUE login request.
2. The server sends the OPAQUE login response and a pending login id.
3. The client completes OPAQUE, which gives `finishLoginRequest`, the OPAQUE
   session key `K` and the export key.
4. The client sends `finishLoginRequest` and the binder
   `HMAC-SHA256(K, "srs-bind-v1" ‖ h ‖ sid)`.
5. The server completes OPAQUE, which gives the server its own `K`.
6. The server checks the binder in constant time.
7. The server creates a *login record*.
8. The server sends the login id and the wrapped identity key.
9. The client unwraps the identity key.
10. The client generates a session key.
11. The client sends a session certificate
    ([Session certificates](accounts.md#session-certificates)).

After step 11, the channel is authenticated as the user.

For an unknown username, the server answers step 2 with a response of the
same shape. Thus nobody can probe for usernames
([Username enumeration](accounts.md#username-enumeration)).

`@serenity-kit/opaque` cannot bind a context into the OPAQUE exchange itself.
Thus the binder is the only channel binding. The binder proves that the login
ran in this channel: a login that someone relays from another channel has a
different `h` and fails.

The login record has an id, the user, the time of creation and an expiry 24
hours later. Each failure returns the same `401` and counts towards the
throttle ([Rate limits](accounts.md#rate-limits)).

## Session certificates

```text
cert = "srs-cert-v1" ‖ user_id (16) ‖ login_id (16) ‖ sid (16) ‖ h (32)
       ‖ session_public (32) ‖ issued_at (8) ‖ expires_at (8)
sig  = Ed25519(identity_private, cert)
```

Every field has a fixed length, so the layout is canonical without a general
encoding. Times are milliseconds since the epoch, big-endian.

The server accepts a certificate only if all these conditions are true:

- the signature verifies with the user's current identity public key;
- `h` and `sid` are the values of this channel;
- `login_id` names a login record of the same user that has not expired or
  ended;
- `expires_at` is not later than the expiry of the login record;
- the identity key is not revoked ([Revocation](lifecycle.md#revocation));
- `issued_at` is within 5 minutes of the server clock, so nobody can backdate a
  certificate to a time before a revocation;
- the channel is not already logged in.

Every failure is the same `401`. The server stores an accepted certificate
with these items:

- its signature;
- the id of the identity key that signed it;
- the server time when the server accepted it.

The server never deletes a certificate, because retained signatures
([Signed requests](requests.md)) need certificates for later verification.

## Resuming a login

A channel can end ([Transport](transport.md)). The client keeps its identity
key and login id in memory. It runs a new handshake and sends a new session
certificate. The certificate names the same login and the new `h`. The client
does not need the password, and the expiry of the login does not move.

The client keeps the identity key in memory only and never writes it to storage.
Thus when you close the client, it can no longer resume.

## Username enumeration

Login start answers known and unknown usernames with responses of the same
shape and timing. Registration start must show that a username is taken. The
rate limit for registration start is the same as for login.

## Rate limits

The server limits handshakes, registration starts and login starts for each
client address and for each username. Five failed logins lock a username for
15 minutes. The database stores the counters, so they stay after a restart.

A lock by username lets anyone who knows a username lock that user out for a
short time. We accept this cost because the lock stops password guessing.

## Storage

| **Row** | **Contents** |
| --- | --- |
| `user` | id, username (fixed at registration), display name |
| `key`, type `opaque_registration`, consumed | the OPAQUE registration record |
| `key`, type `identity` | identity public key, wrapped private key, created, revoked or retired time |
| `key`, type `login` | login record: user, created, expires, ended |
| `key`, type `certificate` | session certificate, its signature, the signing identity key's id, and when it was accepted |
| `key`, pending types | pending registration and login state, consumed once, expiring in 10 minutes |

`key` rows reference `user` with `onDelete: restrict`.
