---
style: ste
summary: >
  Where everything is in the repository: the source folders, the scripts, the
  tests, the book, the Rust crates and the sample app, which files are not
  committed, and the files of the design book.
links: [documentation]
---

# Repository layout

Status: **Implemented**, except the folders marked *planned*.
`scripts/check-book.ts` checks the paths that the book names.

```text
src/
  auth/            OPAQUE service, /key routes, signing, limits, keys
    service/         registration, login and key handlers
  client/          browser-safe TypeScript client
    wasm/            the client's WebAssembly protocol (generated, committed)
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
                   check-design.ts, compile-pdf.sh, protocol-source-hash.ts, build-native.ts,
                   build-wasm.ts, build-server.ts, bench.ts, bench-chapter.ts, bench-charts.ts,
                   container-dirs/ for Containerfile.rust, and
                   conformance-case.ts for writing new cases
spec/              end-to-end tests through the app, and the browser test
  conformance/     the TypeScript runner for conformance/
  fixtures/        schemas and databases the tests use
  helpers/         test server, sign-in and client helpers, the Turso stand-ins
  unit/            unit tests by module
design/            this book: index.md, index.typ, and one folder per part
                   with one .md file per chapter
dist/              generated design book PDFs (srs.pdf, srs-dark.pdf); not committed
templates/         example schema folders for common patterns
doc/               generated API reference (bun run docs); not committed
conformance/       language-neutral conformance suites
  protocol/          protocol cases by topic
  schema/ query/ access/ http/   the other suites
apps/sample/       a Tauri 2 app with an embedded device store, and its test bridge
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
srs-design.pdf     a committed copy of the light-mode design book
.env.example       every setting, with defaults
AGENTS.md          entry point for agents; CLAUDE.md is a copy
```

Do not commit generated and local files: `node_modules/`, `.migrations/`
(the library's own development migrations), databases, `.env`,
`dist/srs.pdf`, `doc/`. A project that uses SRS commits its `.srs/` folder,
which the `init` command writes. The client's WebAssembly build in
`src/client/wasm/` is generated, but you commit it, because projects install
SRS from a GitHub tag and do not build Rust.

## Design book files

[Developer documentation](../governance/documentation.md) gives the rules for
these files.

| **File** | **Contents** |
| --- | --- |
| `design/index.md` | The design title and the chapter files in reading order |
| `design/index.typ` | The PDF template: the logotype, the palette, the page styles, the parts and the Markdown renderer. It is the only Typst source |
| `design/<part>/<chapter>.md` | One chapter, with its frontmatter: `style`, `summary` and `links` |
| `scripts/compile-pdf.sh` | Builds `dist/srs.pdf` and `dist/srs-dark.pdf` (`bun run design`) |
| `scripts/check-design.ts` | Checks the documentation rules and the writing styles |
| `scripts/check-book.ts` | Checks that the paths, scripts and commands the book names exist |

The parts are `vision`, `requirements`, `architecture`, `security`,
`engineering`, `delivery`, `operations`, `brand`, `governance` and
`benchmark`. `scripts/bench-chapter.ts` generates the `benchmark` part, which
is not a source of truth.
