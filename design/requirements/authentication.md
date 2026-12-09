---
style: ears
summary: >
  The requirements for the authentication routes of the bearer transport:
  the key rows and their lifecycle, registration, login, unknown usernames,
  key status and deletion, rate limits, lifetimes and purging, keypairs,
  errors, the environment and the security properties.
links: [accounts, data-model]
---

# Authentication routes

Status: **Implemented** in `src/auth/routes.ts` and `src/auth/service/`. The
tests are `spec/auth-http.test.ts`, `spec/auth-registration.test.ts` and
`spec/auth-login.test.ts`. The Rust file is `crates/srs-server/src/bearer.rs`,
and `spec/rust-server.test.ts` checks it. These are the routes of the bearer
transport. The Noise transport uses the routes in
[Accounts and login](../security/accounts.md) instead.

SRS uses OPAQUE for password-authenticated key exchange, and Ed25519 JWKs
from `@noble/curves` for authentication keypairs. The application is
stateless: every temporary value lives in the hidden `key` table, not in
process memory.

There is no `/auth` namespace. Authentication uses `/key`, because the
persisted state is a key row, and the REST paths map directly to that table.

Applications usually use the browser-safe client, not these routes directly.
The client API reference (TypeDoc) describes `register()`, `login()` and
session storage.

## Goals and non-goals

Implemented:

- OPAQUE registration and login;
- a single `/key` surface for both flows;
- the server-side OPAQUE setup from the environment;
- registration records, login state, and sessions persisted in the key table;
- one-time consumption of registration and login state;
- 24-hour sessions with no refresh flow;
- Ed25519 keypairs generated for every flow;
- automatic purging of expired rows;
- per-user and per-client login rate limiting with temporary lockout;
- request signing with the client key of the session;
- owner-based authorization.

Not implemented yet:

- refresh tokens;
- multi-device session management;
- key rotation and revocation APIs.

## Key row lifecycle

The `key` table stores four kinds of rows. [Data model](data-model.md) gives
the columns.

### Pending registration

`POST /key` with `"type": "opaque_registration"` creates this row.

| **Field** | **Value** |
| --- | --- |
| `type` | `opaque_registration` |
| `jwk` | Client public JWK |
| `material` | Pending username, display name, and future user id |
| `expires_at` | Now + 10 minutes |
| `consumed_at` | `NULL` |
| `user_id` | `NULL` |
| `owner` | `NULL` |

The response includes the OPAQUE `registrationResponse` and the ephemeral
public JWK of the server.

### Finished registration

This is the same row after `PATCH /key/:id` with `registrationRecord`.

| **Field** | **Value** |
| --- | --- |
| `type` | `opaque_registration` |
| `jwk` | Client public JWK |
| `material` | OPAQUE registration record |
| `expires_at` | `NULL` |
| `consumed_at` | Finish time |
| `user_id` | New user id |
| `owner` | New user id |

### Pending login

`POST /key` with `"type": "opaque_login_state"` creates this row.

| **Field** | **Value** |
| --- | --- |
| `type` | `opaque_login_state` |
| `jwk` | Server private JWK |
| `client_jwk` | Client public JWK |
| `material` | OPAQUE `serverLoginState` |
| `expires_at` | Now + 10 minutes |
| `consumed_at` | `NULL` |
| `user_id` | User id, or `NULL` for an unknown username |
| `owner` | User id, or `NULL` for an unknown username |

### Session

A successful `PATCH /key/:id` with `finishLoginRequest` creates this row.

| **Field** | **Value** |
| --- | --- |
| `type` | `session` |
| `jwk` | Server private JWK copied from the login state |
| `client_jwk` | Client public JWK copied from the login state |
| `material` | Raw OPAQUE `sessionKey` |
| `expires_at` | Now + 24 hours |
| `consumed_at` | `NULL` |
| `user_id` | Authenticated user id |
| `owner` | Authenticated user id |

The session response includes the public JWK of the server, the user id, and
the expiry. The client keeps its `sessionKey` and its own private key locally.
Applications usually store the session key in `localStorage`. The provided
client does this itself.

## Requirements: key rows

### Atomic registration finish
When a registration finishes, the server shall do these steps in one transaction: consume the pending row with `UPDATE ... RETURNING`, insert the user with the pre-generated UUID, store the registration record, and link the key row to the user.

### Ephemeral registration key
The server shall discard the private key of the registration keypair and return only its public key to the client.

### No refresh
When a session expires, the client shall log in again, because there is no refresh flow.

## Registration flow

```text
client                                      server
  |                                            |
  | opaque.client.startRegistration(password)   |
  |------------------------------------------->|
  | POST /key                                  |
  | { type: "opaque_registration",             |
  |   username, displayName,                   |
  |   registrationRequest, clientPublicKey }   |
  |                                            | validate fields
  |                                            | check unique username
  |                                            | create pending key row
  |                                            | create user id (UUIDv7)
  |                                            | OPAQUE registration response
  |                                            | generate ephemeral server JWK
  |<-------------------------------------------|
  | 201 { id, type, expiresAt,                 |
  |       registrationResponse, serverPublicKey}
  |                                            |
  | opaque.client.finishRegistration(...)      |
  |------------------------------------------->|
  | PATCH /key/:id                             |
  | { registrationRecord }                     |
  |                                            | consume pending row
  |                                            | insert user
  |                                            | store registration record
  |<-------------------------------------------|
  | 200 { id, type, userId, consumedAt }       |
```

### Start registration

```http
POST /key
Content-Type: application/json

{
  "type": "opaque_registration",
  "username": "alice",
  "displayName": "Alice",
  "registrationRequest": "...",
  "clientPublicKey": {
    "kty": "OKP",
    "crv": "Ed25519",
    "x": "..."
  }
}
```

Response:

```http
HTTP/1.1 201 Created
Location: /key/0190c9d2-...
Content-Type: application/json

{
  "id": "0190c9d2-...",
  "type": "opaque_registration",
  "expiresAt": "2026-11-08T12:40:00.000Z",
  "registrationResponse": "...",
  "serverPublicKey": { "kty": "OKP", "crv": "Ed25519", "x": "..." }
}
```

Validation:

- `username`: 1–100 characters;
- `displayName`: optional, up to 100 characters;
- `registrationRequest`: a non-empty string;
- `clientPublicKey`: an Ed25519 public JWK without private material.

### Finish registration

```http
PATCH /key/0190c9d2-...
Content-Type: application/json

{ "registrationRecord": "..." }
```

Response:

```json
{
  "id": "0190c9d2-...",
  "type": "opaque_registration",
  "userId": "0190c9d2-...",
  "consumedAt": "2026-11-08T12:31:00.000Z"
}
```

## Requirements: registration

### No email
The registration routes shall not take `email`.

Email, if an application uses it, is an optional, freeform, unverified profile field. A client can set it later through the normal user resource. SRS never uses it to prove identity.

### Duplicate username at start
If a registration start names a username that exists, then the server shall answer `409`.

### Bad pending row
If a registration finish names a missing, expired or consumed row, then the server shall answer `401`.

### Duplicate username at finish
If a registration finish finds that the username exists, then the server shall answer `409`.

### Kept record
The server shall keep the finished registration record for later logins, and shall never return it from `GET /key/:id`.

## Login flow

```text
client                                      server
  |                                            |
  | opaque.client.startLogin(password)         |
  |------------------------------------------->|
  | POST /key                                  |
  | { type: "opaque_login_state",              |
  |   username, startLoginRequest,             |
  |   clientPublicKey }                        |
  |                                            | look up user
  |                                            | load registration record
  |                                            |   (or null for unknown user)
  |                                            | OPAQUE login response
  |                                            | generate server JWK
  |                                            | create pending login row
  |<-------------------------------------------|
  | 201 { id, type, expiresAt,                 |
  |       loginResponse, serverPublicKey }     |
  |                                            |
  | opaque.client.finishLogin(...)             |
  |------------------------------------------->|
  | PATCH /key/:id                             |
  | { finishLoginRequest }                     |
  |                                            | consume login row
  |                                            | verify OPAQUE exchange
  |                                            | create session row
  |<-------------------------------------------|
  | 200 { sessionId, userId, type,             |
  |       expiresAt, serverPublicKey }         |
```

### Start login

```http
POST /key
Content-Type: application/json

{
  "type": "opaque_login_state",
  "username": "alice",
  "startLoginRequest": "...",
  "clientPublicKey": { "kty": "OKP", "crv": "Ed25519", "x": "..." }
}
```

Response:

```json
{
  "id": "0190c9d2-...",
  "type": "opaque_login_state",
  "expiresAt": "2026-11-08T12:40:00.000Z",
  "loginResponse": "...",
  "serverPublicKey": { "kty": "OKP", "crv": "Ed25519", "x": "..." }
}
```

### Finish login

```http
PATCH /key/0190c9d2-...
Content-Type: application/json

{ "finishLoginRequest": "..." }
```

Response:

```json
{
  "sessionId": "0190c9d2-...",
  "userId": "0190c9d2-...",
  "type": "session",
  "expiresAt": "2026-11-09T12:31:00.000Z",
  "serverPublicKey": { "kty": "OKP", "crv": "Ed25519", "x": "..." }
}
```

## Requirements: login

### Unknown usernames
When a login start names an unknown username, the server shall call OPAQUE with a null registration record and a dummy UUID, store a login row with `user_id = NULL`, and return the same response shape, status and field names as for a known username.

For a known username, the server loads the registration record. Thus nobody can tell an unknown username from a known one at login start.

### Failed finish
If a login finish has a login row with no `user_id`, or a failed OPAQUE exchange, then the server shall answer `401` with `Invalid username or password`.

### Session key never returned
The server shall never return the OPAQUE `sessionKey` in an HTTP response.

The client gets it directly from `opaque.client.finishLogin`. The session row stores that raw value.

### Signature key
The server shall verify request signatures with the client public key that the client sent at login, not with the session key.

### One-time login row
If a client replays a successful login finish, then the server shall answer `401`, because a login row can be consumed only one time.

## Key status and deletion

### Status

```http
GET /key/0190c9d2-...
```

Response:

```json
{
  "id": "0190c9d2-...",
  "type": "session",
  "expiresAt": "2026-11-09T12:31:00.000Z",
  "consumedAt": null,
  "userId": "0190c9d2-..."
}
```

### Delete

```http
DELETE /key/0190c9d2-...
```

## Requirements: key status and deletion

### Safe status
The status response shall contain only safe metadata, and never `jwk`, `client_jwk`, `material`, registration records, login state or session keys.

### Status headers
When the server receives `HEAD /key/:id`, the server shall answer with the same headers as `GET`, without a body.

### Purge before lookup
When the server looks up a key, the server shall first purge expired rows.

### Missing key
If a key is expired or deleted, then the server shall answer `404`.

### Malformed id
If a key id is not a valid UUID, then the server shall answer `400`.

### Delete a key
When the server receives `DELETE /key/:id`, the server shall delete the session for logout or abort the pending registration or login flow, and answer `204`.

### Delete a missing key
If a delete names a missing key, then the server shall answer `404`.

## Requirements: rate limiting

### Start limit
If a username or a client makes more than 30 login starts in a minute, then the server shall answer `429`.

### Lockout
When a login finish fails five times for a username, the server shall lock that username for 15 minutes.

### Clear on success
When a login succeeds, the server shall clear the failure count of the username.

### Shared counters
The server shall keep the counters in the system `auth_limit` table, so that they survive restarts and every server process shares them.

### Existing sessions
While a username is locked, the lock shall apply to login starts only, and existing sessions shall keep working.

## TTLs and purging

| **State** | **TTL** |
| --- | --- |
| Pending registration | 10 minutes |
| Pending login state | 10 minutes |
| Session | 24 hours |
| Finished registration record | No expiry |

Purging runs this statement:

```sql
DELETE FROM key
WHERE expires_at IS NOT NULL
  AND expires_at <= now
```

## Requirements: purging

### Purge triggers
When a registration starts, a login starts, or a client reads key status, the server shall purge expired rows.

### Session lifetime
The session TTL shall also be the lifetime of the server-side session keypair and the stored client public key, and the server shall discard both when it purges or deletes the session row.

## Keypairs

Every registration and login creates new keypairs on both sides.

| **Flow** | **Client keypair** | **Server keypair** | **Client private key** | **Server private key** |
| --- | --- | --- | --- | --- |
| Registration | Generated for the request | Generated for the response | Client-managed | Discarded after response |
| Login | Generated for the request | Generated for the response | Client-managed | Copied into the session row |
| Session | Existing login client key | Existing login server key | Client-managed | Stored until expiry or deletion |

## Requirements: keypairs

### Stored keys
The server shall store only public client keys and its own private key.

### Lost session row
If the session row is lost or expires, then the server half of the pair shall become invalid.

## Storage mapping

The auth REST paths map to the key table, not to a hand-written auth
namespace:

| **Request** | **Database effect** |
| --- | --- |
| `POST /key` + `opaque_registration` | Insert a pending registration key row |
| `POST /key` + `opaque_login_state` | Insert a pending login key row |
| `GET /key/:id` | Read safe metadata from a key row |
| `PATCH /key/:id` + `registrationRecord` | Consume registration state, insert user |
| `PATCH /key/:id` + `finishLoginRequest` | Consume login state, insert session |
| `DELETE /key/:id` | Delete a key row |

## Requirements: storage

### No generic access
The generic JSON:API routes shall not read or change key rows, because `key` is hidden.

## Error responses

Auth errors use the standard JSON:API error document:

```json
{
  "errors": [
    {
      "status": "401",
      "title": "Unauthorized",
      "detail": "Login state is invalid, expired, or already used"
    }
  ]
}
```

| **Condition** | **Status** |
| --- | --- |
| Malformed body, field, UUID, or JWK | `400` |
| Missing, expired, consumed, or invalid auth state | `401` |
| Missing key row | `404` |
| Duplicate username | `409` |
| Too many login starts or failed logins | `429` |
| Unknown `type` in `POST /key` | `400` |
| Both finish fields or neither | `400` |

## Environment

Generate `OPAQUE_SERVER_SETUP` one time, and keep it secret:

```bash
bunx @serenity-kit/opaque create-server-setup
```

## Requirements: environment

### Required setup
If `OPAQUE_SERVER_SETUP` is missing at server startup, then the server shall stop immediately.

Never commit the value.

## Security properties

Implemented:

- passwords never cross the network;
- the server stores the OPAQUE `serverLoginState`, the registration records,
  and the session keys, not client-visible tokens;
- one-time registration and login state;
- short-lived pending state;
- automatic expiry;
- safe status responses that never show key material;
- unknown usernames get the same start response shape;
- the server never logs or returns a plaintext password or session key;
- login rate limiting and temporary lockout;
- owner-based row authorization and sharing;
- opt-in request signing with single-use nonces.

Deferred:

- key rotation and revocation APIs;
- multi-device session management;
- refresh tokens.
