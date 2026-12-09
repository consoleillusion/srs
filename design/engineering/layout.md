---
style: ste
summary: >
  Generated and local files are not committed: `node_modules/`, `.migrations/` (the library's own development migrations), databases, `.env`, `dist/srs.pdf`, `doc/`. A project using SRS commits its `.srs/` folder, written by the `init` command.
links: []
---

# Repository layout

Status: **Implemented**, except the folders marked *planned*. The paths the
book names are checked by `scripts/check-book.ts`.

```text
src/
  auth/            OPAQUE service, /key routes, signing, limits, keys
    service/         registration, login and key handlers
  client/          browser-safe TypeScript client
  console/         the `console` command: the browser page and its server
  db/              schema loading, derivation, building, views, migrations,
                   backup and restore
    build/           columns, relations, DDL, plans, views
    derive/          join tables and inverse relations
  helper/          database connection
  native/          loader for the Rust native module
  schema/          sample user schemas
    system/          system schemas, always loaded
  seed/            sample JSON:API documents for tests
  server/          Hono app, transport layer, registry, queries, mutations
    app/             routes, guard, CRUD and relationship handlers
    mutations/       write-document parsing and row writes
  cli.ts           `srs` command: init, serve, publish, console, backup, restore and more
  commands.ts      the commands behind the CLI
  publish.ts       the `publish` command: build a database and upload it to Turso
  serverless.ts    the request handler for serverless platforms
  index.ts         public library exports
scripts/           `bun run try`, test-remote.ts, check-package.ts, check-book.ts,
                   build-native.ts, build-wasm.ts, build-server.ts,
                   container-dirs/ for Containerfile.rust, and
                   conformance-case.ts for writing new cases
spec/              end-to-end tests through the app, and the browser test
  conformance/     the TypeScript runner for conformance/
  fixtures/        schemas and databases the tests use
  helpers/         test server, sign-in and client helpers, the Turso stand-ins
  unit/            unit tests by module
design/            this book: one .md file per chapter, index.typ, build.sh
dist/              generated design book PDF (srs.pdf); not committed
templates/         example schema folders for common patterns
doc/               generated API reference (bun run docs); not committed
conformance/       language-neutral conformance suites
  protocol/          protocol cases by topic
  schema/ query/ access/ http/   the other suites
crates/            Rust crates (v0.8)
  srs-native/      the Node-API module Bun loads during the replacement
  srs-protocol/    the wire protocol; tests/conformance.rs runs conformance/protocol/
  srs-protocol-wasm/ the protocol as WebAssembly (bun run build:wasm)
  srs-schema/      the schema engine; tests/conformance.rs runs conformance/schema/
  srs-query/       queries and access; tests/conformance.rs runs conformance/query/ and access/
  srs-store/       the embedded and remote databases
  srs-server/      the srs program: init, serve, transport, accounts, JSON:API
Cargo.toml         the Rust workspace
.github/workflows/ CI
Containerfile      container image (Podman or Docker)
Containerfile.rust container image of the Rust binary alone
CHANGELOG.md       every released version
compile.sh         builds the design book for the release workflow
.env.example       every setting, with defaults
AGENTS.md          entry point for agents; CLAUDE.md is a copy
```

Generated and local files are not committed: `node_modules/`, `.migrations/`
(the library's own development migrations), databases, `.env`,
`dist/srs.pdf`, `doc/`. A project using SRS commits its `.srs/` folder, written by
the `init` command.

## Design book files

| **File** | **Contents** |
| --- | --- |
| `index.typ` | The logotype, brand colours, page styles, parts, chapter order and Markdown renderer; the only Typst source |
| `build.sh` | Compiles the book to `dist/srs.pdf` |
| `why.md`, `introduction.md`, `goals.md`, `stack.md`, `architecture.md` | Part I |
| `schema.md`, `migrations.md`, `authored-views.md`, `existing-databases.md`, `access-control.md`, `http-api.md` | Part II |
| `threat-model.md`, `transport.md`, `accounts.md`, `requests.md`, `lifecycle.md`, `encryption.md` | Part III |
| `operations.md`, `implementation.md`, `roadmap.md` | Part IV |
| `contributing.md`, `layout.md`, `decisions.md`, `status.md` | Part V |
| `ref-schema.md`, `ref-data-model.md`, `ref-api.md`, `ref-auth.md`, `ref-deployment.md`, `ref-development.md`, `ref-console.md`, `ref-branding.md` | Part VI |
