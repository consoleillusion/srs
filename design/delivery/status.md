---
style: ste
summary: >
  Everything with state **Next**, **Later** or **Open** in [Roadmap](roadmap.md).
links: [roadmap, accounts#login, transport, accounts, requests]
---

# Status and verification

Status: **Implemented** — kept current with every change.

## Built

- Schema generation, relations, views, deterministic migrations, a meta-schema
  check of every schema file, generated TypeScript types and a descriptive
  catalog.
- The JSON:API, and access control with visibility, sharing, roles,
  inheritance, and an append-only audit log.
- The Noise transport, the default: pinned server keys, the NK handshake,
  sealed requests and responses, replay protection and strict mode.
- Accounts over it: OPAQUE with identity keys, logins bound to the channel,
  session certificates, resume, every request signed and retained, an offline
  signature verifier, and the full account lifecycle, including revocation,
  admin resets, disabling users and server key rotation.
- The bearer transport for TLS deployments.
- Operations: request limits, rate limiting, health checks, request logging,
  metrics, backups and restore, graceful shutdown, CI and a container image.
- The `console` command, a browser page for using a server over the Noise
  transport, and `bun run try`, which starts a server and the console
  together; both are tested in headless Chrome, including without
  `crypto.subtle`.
- Conformance: a protocol suite of frozen fixtures, including the published
  Noise vectors and strict Ed25519 edge cases.
- The protocol in Rust (`crates/srs-protocol`): it passes the protocol suite
  natively and as WebAssembly, and with `SRS_IMPL_PROTOCOL=rust` the server
  runs its protocol through the native module (`crates/srs-native`) and passes
  every test. `spec/native-protocol.test.ts` compares the two implementations
  on random and malformed inputs.
- The schema engine in Rust (`crates/srs-schema`): loading schema files
  (JSON, YAML, `$ref`), the meta-schema check, share and join tables, tables,
  views, authored views and migration plans. It passes the schema suite, and
  with `SRS_IMPL_SCHEMA=rust` every test passes. `spec/native-schema.test.ts`
  checks that both engines give the same loaded schemas, built schema, error
  messages and migrations for every schema set in the repository.
- The query compiler and access decisions in Rust (`crates/srs-query`): list
  query parsing, the SQL for lists, single rows and batches, filters across
  relationships, and the owner, visibility, share, role and inheritance
  conditions. They pass the query and access suites (the access cases on an
  in-memory SQLite database), and with `SRS_IMPL_QUERY=rust` and
  `SRS_IMPL_ACCESS=rust` every test passes. `spec/native-query.test.ts`
  compares both engines on generated queries for every resource of every
  schema set, every viewer kind, and dates in three time zones.
- Storage in Rust (`crates/srs-store`): the embedded database on the same
  Turso engine and version as the TypeScript driver, and a remote Turso
  database over Turso's HTTP protocol. With `SRS_IMPL_STORE=rust` the server
  reaches the database only through the native module; every test passes, and
  the conformance suites pass over the network against the local Turso
  stand-in (`bun run test:remote --stub`). CI runs them against Turso Cloud
  too.
- The server in Rust (`crates/srs-server`): one program, `srs`, with the
  system schemas built in. It serves the Noise and bearer transports,
  accounts and their lifecycle, and the JSON:API, with metrics and scheduled
  backups, and has the `init`, `serve`, `migrate`, `backup`, `restore`,
  `rotate-keys`, `verify-signatures`, `import`, `publish`, `console` and
  `health` commands; `import` writes the same schema files and report as the
  TypeScript one, and an owner `publish` registers logs in with the
  TypeScript client.
  `Containerfile.rust` builds an image of the binary alone, which CI starts
  and checks. It passes the HTTP suite
  with no Bun process, on the embedded database and on a remote one through
  the stand-in; `spec/rust-server.test.ts` runs its other features. `bun run
  build:server` builds it as a static Linux binary, which CI tests and each
  release carries. Its `init` writes the same configuration, migrations and
  types as the TypeScript one, so either server can serve a folder the other
  initialised.

## Specified, not built

Everything with state **Next**, **Later** or **Open** in [Roadmap](roadmap.md).

## Known gaps in what is built

- In the bearer transport, the session public key sent at login is not bound
  to the OPAQUE exchange, so an active attacker can replace it. The bearer
  transport requires TLS, which prevents this; the Noise transport removes the
  gap by design ([Login](../security/accounts.md#login)).
- A parent's owner cannot moderate inherited child rows.
- Only SQLite and Turso database files can be imported, and only those
  databases can be served, embedded or on Turso Cloud; PostgreSQL and MySQL
  follow in v1.1.
- Markdown tables take their column widths from the table shape; the old
  per-table Typst `columns:` settings are not carried over.
- The branding chapter describes the two logo specimens rather than printing
  them; the title page remains the rendered example.
- The native module is built and tested on Linux. CI builds it on macOS and
  Windows, which closes v0.8.0 once it passes there.
- The WebAssembly build exposes only the conformance runner; the browser
  client keeps using the TypeScript protocol until its API is added.
- With the Rust schema engine, a YAML syntax error is worded by the Rust YAML
  parser, and a file with several meta-schema problems may list them in a
  different order; both still name the file, document, line and keyword.
- The serverless handler is TypeScript: serverless platforms run JavaScript
  functions, not a server program.
- The static binary is built for Linux on x86-64. On macOS and Windows
  `bun run build:server` builds an ordinary program for that system.
- In the `schemas.json` the Rust `init` writes, the system schemas' `source`
  is their path inside the repository, since they are built into the binary.

## Open questions

- How compiled Rust code reaches projects that install SRS from a GitHub tag:
  native modules per platform committed, attached to releases, or built on
  install. Needed before the native module is on by default.

## How the protocol is checked

SRS is checked by working code, tests and use over time, not by outside
review. The transport and account protocol is accepted while all of these
hold:

1. The Noise handshake passes the published Noise test vectors for
  `Noise_NK_25519_ChaChaPoly_BLAKE2s`.
1. Every rule in [Transport](../security/transport.md), [Accounts and login](../security/accounts.md) and [Signed requests](../security/requests.md) has a test, including
  these attacks: replayed, reordered, truncated and cross-channel envelopes;
  responses swapped between requests; a login relayed through a second
  channel; a swapped session key; a certificate from another channel or
  login; a revoked identity key; a downgrade to a clear route; a forged
  key-rotation statement.
1. The protocol conformance suite passes.
1. Every problem found in real use gets a test that would have caught it.
