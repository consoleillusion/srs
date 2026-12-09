---
style: ste
summary: >
  The plan that builds SRS in three stages: the TypeScript reference, the Rust
  replacement piece by piece with conformance suites, and pluggable databases.
  Also the conformance case format, fixtures, the client and the libraries.
links: [roadmap, transport, accounts, requests, lifecycle, status, deployment, operations]
---

# Implementation plan

Status: **Specified**. Stage 1 is done. In Stage 2, every piece is built, and
the Rust program serves on its own. The remaining task is to run it in
production (v0.9, [Roadmap](../delivery/roadmap.md)).

## Decision

[Roadmap](../delivery/roadmap.md) gives the tasks for each stage:

- Stage 1 is the series v0.2 to v0.7.
- Stage 2 is v0.8 and v0.9, and it ends with the `v1.0.0` release.
- Stage 3 is v1.1.

First, SRS is finished and made stable in TypeScript. The TypeScript server
then becomes the reference implementation. A Rust server replaces it piece by
piece. Each piece must be proved equivalent before it is switched on. The end
state is a single Rust binary with a pluggable database. The client stays
TypeScript.

TypeScript comes first for two reasons. The protocol and the API become
settled where changes are cheap. And every Rust piece has a working
implementation to check against. The replacement goes piece by piece, so SRS
works at every step, and you can switch a faulty piece back.

## Stage 1: TypeScript reference

Build everything that this book specifies on the current TypeScript server
and client:

- the Noise transport ([Transport](../security/transport.md));
- accounts and identity keys ([Accounts and login](../security/accounts.md));
- signed requests ([Signed requests](../security/requests.md));
- the account lifecycle ([Account lifecycle](../security/lifecycle.md)).

The stage is complete when these conditions are true:

- Every specified feature is built, and every rule has a test.
- The protocol passes the checks in
  [Status and verification](../delivery/status.md): the published Noise test
  vectors, the attack tests and the conformance suites.
- The wire format is frozen. Every protocol string has a version
  (`srs-noise-v1`, `srs-req-v1`, `srs-cert-v1` and so on). A frozen version
  never changes. Only a new version can replace it.
- The conformance suites below exist, and the TypeScript implementation
  passes them.
- SRS has run in at least one real deployment without a protocol change.

## Conformance suites

Each replaceable piece has a language-neutral conformance suite. The suite is
a set of input and expected-output files in a shared folder
(`conformance/<piece>/`), with a small runner in each language. Both
implementations must pass the same files.

- **Protocol:** fixed keys and random values, with the exact bytes of every
  handshake message, envelope, binder, certificate and signature. The suite
  also has the signed requests of the bearer transport. It also has invalid
  inputs and the error that each one must cause.
- **Schema engine:** schema folders, with the built schema, the generated SQL
  and the migration state that each one must give.
- **Query compiler:** a resource, a caller and a query string, with the
  expected SQL and parameters.
- **Access decisions:** a row, a caller and an operation, with the expected
  decision.
- **HTTP:** request and response pairs that run against a seeded database.
  These are the end-to-end tests, rewritten to drive the server over HTTP
  only. Thus they test any implementation.

Also, while both implementations of a piece exist, CI runs randomised
differential tests. These tests send the same inputs through both
implementations. They fail on any difference.

## Case format

Each case is one JSON file under `conformance/<suite>/`, in subfolders as
necessary:

```json
{ "description": "What the case shows",
  "operation": "encoding.certificate",
  "input": { "sid": "303132…", "issuedAt": 1764000000000 },
  "output": "7372732d…" }
```

- `operation` names what to run. Each implementation keeps a table from
  operation names to its own code (`spec/conformance/operations.ts` in
  TypeScript).
- A case has exactly one of `output` (the expected result) or `error` (the
  expected error code).
- Error codes are stable strings, such as `invalid-length`. Every
  implementation reports the same code for the same failure.
- Bytes are lowercase hex strings. Integers that fit in 53 bits are JSON
  numbers. Wider integers are decimal strings.
- The runner compares results as canonical JSON. Thus the field order in an
  `output` object is important, and the case sets it.

## Operations

| **Operation** | **Input** | **Output** |
| --- | --- | --- |
| `schema.build` | Schemas, and `only`: `user` (default) or `system` | Every table, trigger and view as `{ key, statements }`, in build order. Errors: `several-keys`, `bad-key-type`, `bad-key-format`, `key-and-id`, `unknown-relation-table`, `duplicate-table`, `link-any-without-join`, `invalid-schema`, and others listed in the TypeScript adapter. |
| `schema.migrate` | Schemas `before` and `after` | The migration statements, in order. |
| `query.list` | Schemas, a resource, a viewer (`user`, `roles`, `anonymous`) and a query string | Each SQL statement a list runs, with its parameters; bytes as `{ "hex": … }`. Errors: `bad-query`, `unknown-resource`. |
| `access.decide` | Schemas, rows to insert, and checks of viewer, operation, resource and id | `allow` or `deny` for each check. |
| `http.session` | Schemas, users to register, admins, and steps | For each step: its status and the values at the paths it selects. |

An HTTP session starts the real server as a process: `bun src/cli.ts`, or the
command in `SRS_CONFORMANCE_SERVER`. The session registers its users through
the Noise channel. It runs each step as one of the users, as nobody
(`as: null`), or outside the channel (`clear: true`).

- A step can `save` a value, such as a new id. Later steps use it as
  `{{name}}`. The session saves the id of each user under the user's name.
- Selected paths are dotted (`data.0.id`). `length` is the length of an array.
  `[type=author]` selects the first element with that field.
- A case selects only values that are the same on every run. It never selects
  generated ids or times.

## Fixtures

Fixtures are frozen files. After you commit a case, it changes only when the
protocol or the behaviour that it sets changes. Review that change as you
review any other change.

You can write a new case by hand or make it with a short script. In both
cases, read and check it before you commit it, because an implementation
cannot check itself against output that it just made. Published vectors, such
as the Noise test vectors, are cases too, and they name their source.

The TypeScript runner is `spec/conformance.test.ts`. It runs with the other
tests. A later implementation must pass the same files.
`bun scripts/conformance-case.ts <case.json> --write` fills in the result of a
new case, so that you can read it.

## Stage 2: Rust, piece by piece

The process that opens the database file locks it. Thus the Rust code and the
TypeScript code cannot run as two processes on the same database. During the
replacement, Rust code runs inside the Bun process as a native module, built
with Node-API (`napi-rs`).

A setting, `SRS_IMPL_<PIECE>=ts|rust`, selects each piece. The default is
`ts` until the Rust piece passes its conformance suite and differential
tests. Then the default is `rust`. The TypeScript version of a piece is
deleted one release after the Rust version becomes the default.

These are the switch points:

- **Protocol.** `src/native/protocol.ts` reads `SRS_IMPL_PROTOCOL`. It gives
  the server its protocol functions from TypeScript or from Rust, with the
  same shapes and error codes. Server code imports protocol functions from
  there. The browser client keeps importing `src/protocol/`.
- **Schema engine.** The entry points of the schema engine (`loadSchemas`,
  `buildSchema` and migration generation) read `SRS_IMPL_SCHEMA` themselves.
  They call `src/native/schema.ts`, which passes JSON both ways.
- **Queries and access.** The query compiler and the access decisions are one
  crate, `srs-query`, with two settings: `SRS_IMPL_QUERY` and
  `SRS_IMPL_ACCESS`. When either is `rust`, `buildRegistry` gives each
  registry a Rust twin. The functions in `src/server/query.ts`, `read.ts` and
  `scope.ts` call it.
- **Storage.** The switch is where SRS opens databases. With
  `SRS_IMPL_STORE=rust`, `openDatabase` and `openRemote` return objects from
  `src/native/store.ts`. The objects have the shapes that the JavaScript
  drivers give, so the code above them does not change.

The pieces are replaced in this order:

1. Protocol core.
2. Schema engine.
3. Query compiler.
4. Access decisions.
5. Storage.
6. HTTP and accounts.

Each piece is mostly pure logic with a narrow interface. Thus you can swap
each piece and not touch the others.

- **Protocol core** (`srs-protocol` crate): the Noise channel, the envelope,
  the replay window, the binder, identity-key wrapping, certificates and
  request signing. It is built for Node-API (server) and WebAssembly
  (client).
- **Schema engine** (`srs-schema`): loading, deriving and building schemas,
  and planning migrations. It also gives a Rust `init` command.
- **Query compiler** (`srs-query`): it turns JSON:API query parameters and
  access rules into SQL and parameters.
- **Access decisions**: the owner, visibility, share, role and inheritance
  checks.
- **Storage** (`srs-store`): the database connection, transactions and
  migrations. From this piece on, Rust owns the database. TypeScript reaches
  the database only through the native module.
- **HTTP and accounts** (`srs-server`): the Rust binary takes over the socket,
  the routing, the OPAQUE handling and the remaining handlers. Bun is no
  longer necessary. The result is one static binary. **Implemented**
  (`crates/srs-server`, `bun run build:server`). It passes the HTTP suite
  with `SRS_CONFORMANCE_SERVER` naming it.

The stage ends when that binary has served techstudy.app in production for
thirty consecutive days on one version. That version becomes `v1.0.0` (D068).

## Stage 3: pluggable databases

One setting chooses a database. With nothing set, SRS uses its embedded
SQLite file and needs no other service. This stays the default.

| **Setting** | **Meaning** |
| --- | --- |
| `SRS_DATABASE_URL` | A remote Turso database (`libsql://…`). **Implemented** in TypeScript (`src/db/remote.ts`), for serverless deployments ([Deployment](../operations/deployment.md)). Later: `postgres://…` and `mysql://…`. |
| `SRS_DATABASE_TOKEN` | The database's access token, kept out of the URL so it can come from a secret store. |

A remote Turso database came before Rust, because the first real deployment
runs on Vercel (D058). Foreign keys are off in every new SQLite session. A
remote session can change between requests. Thus every write turns foreign
keys on first. Every transaction runs on its own session, which turns them on
before `BEGIN`.

Only after Rust owns the storage, `srs-store` gets a dialect layer for
PostgreSQL and MySQL beside SQLite. The differences that it must cover are
known:

- JSON aggregation in views;
- UUID storage;
- the `updated_at` triggers;
- `RETURNING`, which MySQL does not have;
- migration planning: SQLite rebuilds tables, and the others can alter them.

The conformance suites of the schema engine and the query compiler get
expected output for each dialect.

With a database server, more than one SRS process becomes possible. For that,
the replay windows, the channel state and the rate limits must move to shared
storage. Until a design for this exists, the rule stays one process for each
database ([Operations](../operations/operations.md)).

## The client

**Implemented** (v0.8.11): `src/client/protocol.ts`, tested by
`spec/client-protocol.test.ts`.

The public API of the client stays TypeScript (D033). By default, the client
runs its protocol through the WebAssembly build of `srs-protocol`. Thus the
client and the Rust server run the same protocol code. OPAQUE comes from
`@serenity-kit/opaque`, which is also WebAssembly.

- `createSecureClient` takes `protocol: 'wasm' | 'ts'`. `wasm` is the default.
- The client loads the module one time, on the first connection. Chrome does
  not compile a large module synchronously on the main thread, so the load is
  asynchronous.
- Where the runtime has no WebAssembly, the client uses the TypeScript
  protocol (`@noble/*`). A module that fails to load is an error, not a
  fallback.
- Both protocols must give the same bytes and the same error codes.
  `spec/client-protocol.test.ts` compares them on random and malformed input.
- Projects install SRS from a GitHub tag and do not build Rust. Thus the
  client build is committed in `src/client/wasm/`, with its bytes embedded in
  `srs-protocol-client-bytes.ts`. It works in Bun, Node, browsers and bundles
  without a separate file (D078).
- The committed build records a hash of the Rust source. The test fails when
  the source changed after the build.

## Libraries

The Rust pieces use vetted libraries for every cryptographic primitive:

- `opaque-ke` for OPAQUE. `@serenity-kit/opaque` is built from it, so both
  sides can share a cipher suite.
- `x25519-dalek`, `blake2`, `hmac` and `chacha20poly1305` for Noise. SRS
  builds the handshake on them in `crates/srs-protocol`, without a Noise
  library (D069).
- `ed25519-dalek`.
- The RustCrypto AEAD and hash crates.
- `zeroize`, which wipes secrets from memory after use.
