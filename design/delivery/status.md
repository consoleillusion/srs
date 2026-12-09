---
style: ste
summary: >
  What is built, what is specified but not built, the known gaps in what is
  built, the open questions, and how the protocol is checked. Keep it current
  with every change.
links: [roadmap, accounts#login, transport, accounts, requests]
---

# Status and verification

Status: **Implemented**. Keep this chapter current with every change.

## Built

- Schema generation, relations, views, deterministic migrations, a
  meta-schema check of every schema file, generated TypeScript types and a
  descriptive catalog.
- The JSON:API, and access control with visibility, sharing, roles,
  inheritance, and an append-only audit log.
- The Noise transport, which is the default: pinned server keys, the NK
  handshake, sealed requests and responses, replay protection and strict mode.
- Accounts over the Noise transport:
  - OPAQUE with identity keys, logins bound to the channel, session
    certificates and resume;
  - every request signed and retained, and an offline signature verifier;
  - the full account lifecycle, with revocation, admin resets, disabled users
    and server key rotation.
- The bearer transport for TLS deployments.
- Operations: request limits, rate limiting, health checks, request logging,
  metrics, backups and restore, graceful shutdown, CI and a container image.
- The `console` command, which is a browser page for a server on the Noise
  transport. Also `bun run try`, which starts a server and the console
  together. Tests run both in headless Chrome, also without `crypto.subtle`.
- Conformance: a protocol suite of frozen fixtures, with the published Noise
  vectors and strict Ed25519 edge cases.
- The protocol in Rust (`crates/srs-protocol`):
  - It passes the protocol suite natively and as WebAssembly.
  - The secure client runs it as WebAssembly by default, also in the browser
    console on plain HTTP. `spec/client-protocol.test.ts` compares it with the
    TypeScript client protocol.
  - With `SRS_IMPL_PROTOCOL=rust`, the server runs its protocol through the
    native module (`crates/srs-native`) and passes every test.
  - `spec/native-protocol.test.ts` compares the two implementations on random
    and malformed inputs.
- The schema engine in Rust (`crates/srs-schema`):
  - It loads schema files (JSON, YAML, `$ref`) and does the meta-schema check.
    It builds share and join tables, tables, views, authored views and
    migration plans.
  - It passes the schema suite. With `SRS_IMPL_SCHEMA=rust`, every test
    passes.
  - `spec/native-schema.test.ts` checks that both engines give the same loaded
    schemas, built schema, error messages and migrations for every schema set
    in the repository.
- The query compiler and access decisions in Rust (`crates/srs-query`):
  - They parse list queries and make the SQL for lists, single rows and
    batches, with filters across relationships. They make the owner,
    visibility, share, role and inheritance conditions.
  - They pass the query and access suites. The access cases use an in-memory
    SQLite database. With `SRS_IMPL_QUERY=rust` and `SRS_IMPL_ACCESS=rust`,
    every test passes.
  - `spec/native-query.test.ts` compares both engines on generated queries for
    every resource of every schema set, every viewer kind, and dates in three
    time zones.
- Storage in Rust (`crates/srs-store`):
  - The embedded database is on the same Turso engine and version as the
    TypeScript driver. A remote Turso database is on Turso's HTTP protocol.
  - With `SRS_IMPL_STORE=rust`, the server reaches the database only through
    the native module, and every test passes.
  - The conformance suites pass over the network against the local Turso
    stand-in (`bun run test:remote --stub`). CI also runs them against Turso
    Cloud.
- The server in Rust (`crates/srs-server`):
  - It is one program, `srs`, with the system schemas built in.
  - It serves the Noise and bearer transports, accounts and their lifecycle,
    and the JSON:API, with metrics and scheduled backups.
  - Its commands are `init`, `serve`, `migrate`, `backup`, `restore`,
    `rotate-keys`, `verify-signatures`, `import`, `publish`, `console` and
    `health`.
  - Its `import` writes the same schema files and report as the TypeScript
    one. An owner that its `publish` registers can log in with the TypeScript
    client.
  - `Containerfile.rust` builds an image of the binary alone, which CI starts
    and checks.
  - It passes the HTTP suite with no Bun process, on the embedded database
    and on a remote one through the stand-in. `spec/rust-server.test.ts` runs
    its other features.
  - `bun run build:server` builds it as a static Linux binary, which CI tests
    and each release carries.
  - Its `init` writes the same configuration, migrations and types as the
    TypeScript one. Thus either server can serve a folder that the other one
    initialised.

## Specified, not built

Everything with the state **Next**, **Later** or **Open** in
[Roadmap](roadmap.md).

## Known gaps in what is built

- In the bearer transport, the login does not bind the session public key to
  the OPAQUE exchange. Thus an active attacker can replace the key. The bearer
  transport requires TLS, which prevents this. The Noise transport removes the
  gap by design ([Login](../security/accounts.md#login)).
- The owner of a parent row cannot moderate inherited child rows.
- SRS can import only SQLite and Turso database files. It can serve only those
  databases, embedded or on Turso Cloud. PostgreSQL and MySQL come in v1.1.
- Markdown tables take their column widths from the table shape. The old
  per-table Typst `columns:` settings are not carried over.
- The branding chapter describes the two logo specimens. It does not print
  them. The title page stays the rendered example.
- The native module is built and tested on Linux. CI builds it on macOS and
  Windows. When it passes there, v0.8.0 is closed.
- With the Rust schema engine, the Rust YAML parser words a YAML syntax error.
  A file with several meta-schema problems can list them in a different order.
  Both still name the file, document, line and keyword.
- The serverless handler is TypeScript. Serverless platforms run JavaScript
  functions, not a server program.
- The static binary is for Linux on x86-64. On macOS and Windows,
  `bun run build:server` builds an ordinary program for that system.
- In the `schemas.json` that the Rust `init` writes, the `source` of each
  system schema is its path inside the repository. The reason is that the
  system schemas are built into the binary.
- The style check (`scripts/check-design.ts`) checks sentence length,
  paragraph length, one instruction per step, the voice and the EARS
  patterns. It does not check the ASD-STE100 dictionary, and it has no
  validator for `sbvr-se`, `gherkin` or `ace`.

## Open questions

- How does compiled Rust code reach the projects that install SRS from a
  GitHub tag? The options are native modules for each platform in the
  repository, modules attached to releases, or a build on install. This
  question must be answered before the native module is on by default.

## How the protocol is checked

Working code, tests and use over time check SRS. Outside review does not. The
transport and account protocol is accepted while all of these conditions are
true:

- The Noise handshake passes the published Noise test vectors for
  `Noise_NK_25519_ChaChaPoly_BLAKE2s`.
- Every rule in [Transport](../security/transport.md),
  [Accounts and login](../security/accounts.md) and
  [Signed requests](../security/requests.md) has a test.
- The tests include these attacks:
  - replayed, reordered, truncated and cross-channel envelopes;
  - responses swapped between requests;
  - a login relayed through a second channel;
  - a swapped session key;
  - a certificate from another channel or login;
  - a revoked identity key;
  - a downgrade to a clear route;
  - a forged key-rotation statement.
- The protocol conformance suite passes.
- Every problem found in real use gets a test that would have caught it.
