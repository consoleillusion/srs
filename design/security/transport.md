---
style: ste
summary: >
  The Noise transport: the primitives, the server keys and their fingerprint,
  the handshake, the encrypted envelope, replay protection, the lifetime of a
  channel, and strict mode. With it, SRS needs no TLS.
links: [requests, accounts, lifecycle#server-key-rotation, accounts#login, accounts#resuming-a-login, http-api]
---

# Transport

Status: **Implemented** in `src/protocol/noise.ts`, `src/protocol/envelope.ts`,
`src/server/noise-handshake.ts`, `src/server/noise-route.ts` and
`src/client/channel.ts`. The Rust files are `crates/srs-protocol/src/noise.rs`,
`crates/srs-protocol/src/envelope.rs`, `crates/srs-server/src/app.rs` and
`crates/srs-server/src/channels.rs`.

## Decision

Under `SRS_TRANSPORT=noise`, all traffic after the handshake goes through a
Noise channel. The channel does these things:

- It authenticates the server by a pinned key.
- It encrypts every request and response.
- It gives forward secrecy.

TLS is not necessary.

## Primitives

- Handshake: `Noise_NK_25519_ChaChaPoly_BLAKE2s`.
- Prologue: the ASCII string `srs-noise-v1`, then the 32-byte fingerprint of
  the server key.
- Signatures ([Signed requests](requests.md)): Ed25519 with strict
  verification. `S` must be below the group order. Keys and `R` must be
  canonical encodings. The verifier refuses keys and `R` of small order. The
  cases in `conformance/protocol/signatures/` set this rule for every
  implementation.
- The server refuses X25519 keys of low order (`invalid-key`).
- Hashes outside Noise: SHA-256. Key derivation: HKDF-SHA256.

NK is the pattern for a client that knows the server's static key in advance
and has no static key of its own. OPAQUE establishes the client's identity
inside the channel ([Accounts and login](accounts.md)). Noise does not.

## Server keys

The `init` command creates a server key bundle and prints its fingerprint. The
bundle has two keys:

- an X25519 static key for Noise;
- an Ed25519 signing key. It signs key rotations
  ([Server key rotation](lifecycle.md#server-key-rotation)) and, as an option,
  responses.

The fingerprint is SHA-256 of `srs-keys-v1 ‖ x25519_public ‖ ed25519_public`.
It is written as `srs1:`, then base32. Each client gets the fingerprint in its
settings: `createSecureClient({ baseUrl, serverKey: "srs1:…" })`.

`GET /noise/keys` returns the public bundle in the clear as JSON. The JSON has
`version`, `x25519` and `ed25519` in base64url, and `fingerprint`. The client
accepts the bundle only if its hash is the pinned fingerprint.

The `SRS_SERVER_KEYS` setting holds the bundle: `srs-keys-v1:`, then the
base64url of its 64 secret bytes. The secret bytes are the X25519 private key,
then the Ed25519 seed. The setting is outside the database, as
`OPAQUE_SERVER_SETUP` is. Back it up separately.

## Handshake

```text
client                                        server
POST /noise/handshake   msg1: e, es  ───────►
                        ◄───────  msg2: e, ee ‖ payload { sid }
```

- Both messages go as raw bytes with the content type
  `application/vnd.srs.noise`.
- Message 1 has an empty payload, so it is exactly 48 bytes. Message 2 has
  the 16-byte `sid` and is 64 bytes.
- `sid` is 16 random bytes that name the channel. It is not a secret.
- After `msg2`, both sides hold two transport keys, `k_c2s` and `k_s2c`, and
  the handshake hash `h`. `h` identifies this channel. Login
  ([Login](accounts.md#login)) and every signature
  ([Signed requests](requests.md)) include `h`.
- A failed handshake returns `400` with no detail.
- The limit is 60 handshakes for each client address in each minute. A
  handshake over the limit gets `429`.
- The server drops a channel when no login authenticates it within 10
  minutes.

## Envelope

Every later request is `POST /noise` with the content type
`application/vnd.srs.noise` and this body:

```text
"SRS1" ‖ sid (16) ‖ n (8, big-endian) ‖ ciphertext
ciphertext = ChaCha20-Poly1305(k_c2s, nonce = n, ad = "SRS1" ‖ sid ‖ n, plaintext)
```

The request plaintext has five length-prefixed fields. Each field is a 4-byte
big-endian length, then the bytes:

```text
method ‖ path_with_query ‖ headers ‖ body ‖ signature
headers = name ‖ value ‖ name ‖ value …   (each length-prefixed, names lowercase)
```

- The envelope carries only `accept`, `content-type` and `x-request-id`. The
  client drops all other headers. Thus nobody can smuggle in a header such as
  a bearer token.
- `signature` is empty before login. After login, it is 64 bytes
  ([Signed requests](requests.md)).
- The network cannot see the paths.

The server decrypts the request and checks the counter
([Replay and ordering](transport.md#replay-and-ordering)). Then it gives an
ordinary request to the application. The response is:

```text
"SRS1" ‖ sid ‖ n ‖ ChaCha20-Poly1305(k_s2c, nonce = n, ad = "SRS1" ‖ sid ‖ n, response)
```

The response uses the same `n` as the request. Thus nobody can attach a
response to another request or another channel. The response plaintext has
four length-prefixed fields:

1. the status, as three ASCII digits;
2. the headers (`allow`, `content-type`, `location`, `retry-after` and
   `x-request-id` only);
3. the body;
4. the server's response signature, which is empty unless the server signs
   responses.

The server gives the decrypted request to the same application. The channel
goes with the request out of band, never as a header. The server applies the
rate limit to the request and logs it once, under its own path, with the
client address of the outer request. A request inside a channel for a path
under `/noise` gets `404`.

Noise permits explicit nonces for transports that deliver messages out of
order, and this transport is such a case. Each key encrypts a given nonce a
maximum of one time:

- The server accepts each request counter a maximum of one time.
- A response uses only the counter of its own request, under the other key.

## Replay and ordering

For each channel, the server keeps the highest counter that it saw. It also
keeps a 1024-bit window of the counters below it, as WireGuard does.

- The server rejects a counter that it saw before, or a counter below the
  window.
- Counters can arrive out of order within the window, so concurrent requests
  work.
- The client increments its counter for every request, also for retries. A
  retry is a new request. The application decides whether it is safe to
  repeat a write.
- The server answers a replayed counter with `409` in the clear, without
  detail. The client then starts a new request.
- The server answers `400` to an envelope that is malformed or that does not
  authenticate. Such an envelope does not use up its counter. Thus a forged
  envelope cannot block a real one.

## Channel lifetime

- A channel ends after 24 hours, after $2^32$ requests, when its login ends,
  or when the server restarts. Channel keys and windows live only in memory.
- The client then runs a new handshake and resumes its login
  ([Resuming a login](accounts.md#resuming-a-login)). It does not ask for the
  password again.
- The server answers an unknown or ended `sid` with `401` in the clear. This
  answer is not authenticated, so an active attacker can forge it. The only
  effect is an extra handshake.

## Strict mode

Under `noise`, the server answers `426 Upgrade Required` to every request
that is not one of the clear routes in [HTTP API](../architecture/http-api.md).
This rule applies whatever the request carries, also a bearer session id. The
client refuses to send anything outside the channel. There is no fallback.
Thus an attacker cannot remove the encryption by making each side believe
that the other side does not have it.
