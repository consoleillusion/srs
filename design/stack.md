# Stack
<!--raw-typst <stack> -->

Status: **Implemented** for the TypeScript stack; the Rust stack is
**Specified**.

## Current stack

| **Concern** | **Choice** | **Notes** |
| --- | --- | --- |
| Runtime | Bun 1.4 or newer | Runs TypeScript directly; no build step. Also the test runner (`bun test`). |
| Language | TypeScript, strict | Type-checked with `tsc --noEmit` (TypeScript 7). |
| HTTP | `hono` | Routing and middleware: body limit, CORS, security headers. |
| Database | `@tursodatabase/database` | SQLite-compatible, with the experimental `views`, `custom_types`, `encryption` and `vacuum` features. Beta software, accepted deliberately. |
| Schema loading | `@apidevtools/json-schema-ref-parser`, `yaml` | Reads JSON and YAML schema files and resolves `$ref`. |
| Validation | `ajv`, `ajv-formats` | Validates write documents and auth messages against JSON Schema. |
| Passwords | `@serenity-kit/opaque` | OPAQUE, compiled to WebAssembly from the Rust `opaque-ke`. |
| Signatures | `@noble/curves` | Ed25519, verified with strict RFC 8032 rules; X25519 for Noise. |
| Ciphers | `@noble/ciphers` | ChaCha20-Poly1305 and XChaCha20-Poly1305. |
| Hashes | `@noble/hashes` | SHA-256, BLAKE2s, HMAC and HKDF. |
| Settings | `dotenv` | Loads `.env` for the CLI. |
| API reference | TypeDoc (`bunx typedoc`) | Fails on any undocumented export. |
| Design book | Typst | `bun run design`. |
| CI | GitHub Actions | Type-check, audit, docs, determinism, tests. |
| Container | `oven/bun` image | Non-root, volumes for data and backups. |

## Protocol code

Every library the transport and accounts need is already in the stack. The
Noise NK handshake is implemented in SRS on these primitives rather than
taken from a little-used Noise package; it must pass the published test
vectors before anything is built on it.

## Planned Rust stack

Used from series v0.8 ([Implementation plan](#implementation)).

| **Crate** | **Use** |
| --- | --- |
| `napi-rs` | Native module loaded by Bun during the piece-by-piece replacement. |
| `wasm-bindgen` | WebAssembly build of the protocol crate for the client. |
| `opaque-ke` | OPAQUE, with the same cipher suite and Argon2 settings as the TypeScript side. |
| `x25519-dalek`, `blake2`, `hmac`, `chacha20poly1305` | Noise NK, built on these primitives in `crates/srs-protocol` rather than with a Noise library (D069). |
| `ed25519-dalek` | Signatures, verified strictly. |
| `hkdf`, `sha2` | RustCrypto key derivation and hashing; `chacha20poly1305` also gives XChaCha20-Poly1305 for the wrapped identity key. |
| `zeroize` | Wipes secrets from memory after use. |
| `serde_json` (key order kept), `indexmap` | The schema engine's JSON, in the same key order as JavaScript objects. |
| `yaml-rust2` | YAML schema files. |
| `icu_collator` | Sorting names exactly as JavaScript's `localeCompare` does, so tables, views and joins come out in the same order. |
| `ryu-js`, `chrono` | Numbers printed as JavaScript prints them, and ISO 8601 times read by the rule both servers share (D070). |
| `axum` on `hyper` | HTTP, when Rust takes over the socket. |
| `sqlx` or `sea-query` | Database access and SQL building for several dialects (v1.1). To be chosen in v1.1.0. |
| `turso` | The embedded database: the same engine, at the same version, that `@tursodatabase/database` wraps. |
| `reqwest`, `tokio` | The remote Turso database over Turso's HTTP protocol, as `@tursodatabase/serverless` speaks it. |

## Library policy

- Every cryptographic primitive comes from a vetted, maintained library. SRS
  never implements a primitive itself; it implements only the protocol joins
  this book specifies.
- Adding or replacing a cryptographic or protocol library needs a decision row
  ([Decision log](#decisions)).
- Any other new dependency must be used, maintained, and pass `bun audit`.
  Unused dependencies are removed.
- `bun.lock` is committed and CI installs with `--frozen-lockfile`.
