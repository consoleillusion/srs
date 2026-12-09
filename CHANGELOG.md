# Changelog

Every released version of SRS, newest first. Each version
is one task in the roadmap (`design/delivery/roadmap.md`), which holds its full
done-when condition. Versions follow semantic versioning; from v1.0.0 a
breaking change to the HTTP API, the protocol or the schema keywords needs a
new major version.

## v0.8.11: Client protocol through WebAssembly

`createSecureClient` runs its protocol through the WebAssembly build of the
Rust protocol crate by default, so the client and the Rust server run the
same protocol code. `protocol: 'ts'` selects the TypeScript protocol, which is
also used where the runtime has no WebAssembly. The client build (221 KB) is
committed in `src/client/wasm/` with its bytes embedded, and
`spec/client-protocol.test.ts` checks it against the Rust source and compares
it with the TypeScript protocol.

## v0.8.10: Benchmark part

`bun run bench:book` writes `design/benchmark/results.md` from the output of
`bun run bench`. The chapter is Part X of the book, and it is marked as
generated and not a source of truth. Charts show throughput, latency, memory
and startup, in a light and a dark version. `bench-results.md` also records
the machine.

## v0.8.9: Design book in parts

The design book follows the rules in `design/governance/documentation.md`.
Each chapter is in a part folder with frontmatter that declares its writing
style, and `design/index.md` gives the reading order. The prose is in
Simplified Technical English, and the requirements part is in EARS.
`scripts/check-design.ts` checks the rules, and `scripts/compile-pdf.sh`
builds a light and a dark PDF. A `v<major>.<minor>.0` release carries the dark
one. The PDF keeps the srs logotype, and sets headings in Schibsted Grotesk
and body text in Atkinson Hyperlegible Next.

## v0.8.8: Tauri sample app

`apps/sample`, a Tauri 2 app with a device store inside: it lists, creates,
edits and deletes notes and tasks, with forms built from the schemas. Its
screens are checked in headless Chrome through a test bridge, the Linux
desktop app is built, and CI builds the Android app as a debug-signed APK.

## v0.8.7: SRS on a device

`crates/srs-server` is also a library. `device::Device` opens a data folder
with an app's schema files, migrates it on every open, creates the one owner,
and answers the app's requests in process, with no port and no login. The
`mimalloc` allocator is now a default feature, so an app can leave it out.

## v0.8.6: srs-server

The server in Rust (`crates/srs-server`): one program, `srs`, with the system
schemas built in. It serves the Noise and bearer transports, accounts and
their lifecycle, and the JSON:API on the embedded database or a remote Turso
one, with metrics and scheduled backups, and has the `init`, `serve`,
`migrate`, `backup`, `restore`, `rotate-keys`, `verify-signatures`, `import`,
`publish`, `console` and `health` commands, and `Containerfile.rust` builds an image of the binary
alone. It passes the HTTP suite with no Bun process.
`bun run build:server` builds it; on Linux on x86-64 it is a static binary,
which CI tests and each release carries as `srs-<version>-linux-x86_64`. Its
`init` and `import` write the same files as the TypeScript ones. The
serverless handler stays TypeScript.

## v0.8.5: srs-store

Storage in Rust (`crates/srs-store`): the embedded database on the `turso`
crate, the same engine and version the JavaScript driver wraps, and a remote
Turso database over Turso's HTTP protocol. With `SRS_IMPL_STORE=rust`,
`openDatabase` and `openRemote` go through the native module, so the server
reaches the database only through Rust; every test passes, and so do the
conformance suites over the network against the local Turso stand-in.

## v0.8.4: Access decisions

The access conditions in Rust (`crates/srs-query`): owner, visibility, share,
role and inheritance, for reads, updates and deletes, and the role and quick
read checks. They pass the access suite, and with `SRS_IMPL_ACCESS=rust`
every test passes.

## v0.8.3: srs-query

The query compiler in Rust (`crates/srs-query`): list query parsing and the
SQL for lists, single rows and batches, with filters across relationships.
It passes the query suite, and with `SRS_IMPL_QUERY=rust` every test passes.
A `date-time` filter value, and a `date-time` column default, is now Unix time
in milliseconds or an ISO 8601 date or date and time with every part in
range; other text is refused with `400` instead of being guessed at.

## v0.8.2: srs-schema

The schema engine in Rust (`crates/srs-schema`): loading schema files (JSON,
YAML, `$ref`), the meta-schema check, share and join tables, tables, views,
authored views and migration plans. It passes the schema conformance suite.
With `SRS_IMPL_SCHEMA=rust`, `loadSchemas`, `buildSchema` and migration
generation use it through the native module and every test passes; the
default stays `ts`.

## v0.8.1: srs-protocol

The wire protocol in Rust (`crates/srs-protocol`): encodings, certificates,
server keys, the Noise NK handshake, envelopes, the replay window, account
messages, request signing and bearer signing. It passes every protocol
conformance case natively and as WebAssembly (`bun run build:wasm`). With
`SRS_IMPL_PROTOCOL=rust` the server uses it through the native module
(`bun run build:native`) and passes every test; the default stays `ts`. New
protocol cases pin strict Ed25519 verification.

## v0.7.3: Book matches code

`bun run docs:check` checks every path, script and command the design book
names against the repository, and that every chapter claiming to be built
names the files and tests that show it.

## v0.7.2: Import reads Turso files

`import` reads sources with the Turso engine, so files it writes, with column
types such as `uuid`, can be imported as well as plain SQLite. `uuid` keys
become row ids and keep their values, `uuid` foreign keys become relations,
and `json`/`jsonb` columns keep any JSON value.

## v0.7.1: srs publish

Builds a site's database in a local file from an SQLite or Turso file
(`--from`) or a folder of JSON:API documents (`--data`), checks it, and uploads
it to Turso as a new database with `turso db import`, retrying an upload that
fails. A database that is not empty is never replaced. Prints the URL and a
new token.

## v0.7.0: Suites on Turso Cloud

`bun run test:remote` runs the protocol, schema, query, access and HTTP
conformance suites against a scratch Turso database named by
`SRS_TEST_DATABASE_URL` and `SRS_TEST_DATABASE_TOKEN`. It empties the database
before each case and refuses one that holds anything it did not create.
Schema cases also apply the SQL they build. `--stub` runs the same cases
against a local server speaking Turso's protocol. CI runs `--stub` on every
push and the real run on `main` and tags.

## v0.6.10: Markdown design book

Every chapter of the design book is a `design/*.md` file; `design/index.typ`
renders them, and `bun run design` writes `dist/srs.pdf`.

## v0.6.9: Turso Cloud

Every uuid is made in code, since Turso Cloud's `uuid7()` returns text.
Statements and transactions retry when the remote connection drops before
`COMMIT`; a drop during `COMMIT` is reported, not retried.

## v0.6.8: Bundlers

Module paths come from `import.meta.url`, so SRS loads under Vite and Node
bundles, such as an Astro site that mounts it.

## v0.6.7: Properties without a type

A property declared only by `oneOf`, `anyOf` or `$ref` is stored as JSON. Ids
and session keys use no Bun-only APIs, so the serverless handler runs on Node.

## v0.6.6: Mount path

Links and bearer signatures include the path the API is mounted under. The
package exports `createServerApp`, `openDatabase` and `applyMigrations`.

## v0.6.5: Required to-many relations

`required: true` on a `many` relation keeps at least one member.

## v0.6.4: Indexed reads

Rows are read from base tables, never through views, so finding a row by id,
a share, an inherited parent or a related row uses an index.
`page[total]=false` skips the count.

## v0.6.3: Serverless handler

`srs/serverless` builds a `Request` to `Response` handler on
the bearer transport from `.srs/schemas.json`, under a base path. `migrate`
applies migrations before a deploy.

## v0.6.2: Remote Turso database

`SRS_DATABASE_URL` and `SRS_DATABASE_TOKEN` select a remote Turso database for
`serve`, `migrate`, `import` and the serverless handler.

## v0.6.1: Real use

The practice quiz site, techstudy.app, runs on SRS.

## v0.6.0: Wire-format freeze

Every protocol string carries `v1`: `srs-noise-v1`, `SRS1`, `srs-keys-v1`,
`srs-register-v1`, `srs-bind-v1`, `srs-identity-wrap-v1`, `srs-cert-v1`,
`srs-req-v1`, `srs-rotate-v1` and `srs-signature-v1`.
