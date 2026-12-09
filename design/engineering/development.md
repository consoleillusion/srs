---
style: ste
summary: >
  In this repository the CLI is run as `bun src/cli.ts <command>`. Where SRS is installed as a dependency of another project, it is `bunx srs <command>`. The book names commands by their name alone (`init`, `serve`, `console`); the CLI prints its own correct invocation in its help and messages (`bun src/cli.ts --help`).
links: [migrations, console, existing-databases, operations, lifecycle#server-key-rotation, deployment, device, roadmap]
---

# Development

Status: **Implemented**.

## Requirements
- Bun 1.4 or newer;
- a writable folder for the SQLite database;
- for the Rust work only, a Rust toolchain (`cargo`); for the WebAssembly
  build, also the target `wasm32-unknown-unknown` and the `wasm-bindgen`
  command at the version in `Cargo.lock`
  (`cargo install wasm-bindgen-cli --version 0.2.130`).

## Running the CLI

In this repository the CLI is run as `bun src/cli.ts <command>`. Where SRS is
installed as a dependency of another project, it is `bunx srs <command>`. The
book names commands by their name alone (`init`, `serve`, `console`); the CLI
prints its own correct invocation in its help and messages
(`bun src/cli.ts --help`).

| **Command** | **Does** |
| --- | --- |
| `init <schemas…>` | Generate migrations, types and keys from schema folders ([Migrations](../architecture/migrations.md)). |
| `serve` | Apply migrations and serve the API. |
| `migrate` | Apply migrations without serving, to the embedded file or the remote database. |
| `console` | Serve the browser console ([Console](../requirements/console.md)). |
| `import <file.db>` | Write schemas for an existing SQLite database; `--data --owner <username>` copies its rows ([Existing databases](../architecture/existing-databases.md)). |
| `backup <file>`, `restore <file>` | Take or restore a verified backup ([Operations](../operations/operations.md)). |
| `verify-signatures` | Check every retained request signature. |
| `rotate-keys` | Start a server key rotation ([Server key rotation](../security/lifecycle.md#server-key-rotation)). |

## Trying it

```bash
bun install
bun run try
```

`bun run try` sets up a throwaway server on the sample schemas in
`src/schema`, starts it and the browser console ([Console](../requirements/console.md)) configured for
each other, and prints a link to open. Keys, data and migrations are kept in
`.try/`; delete that folder to start again. Add `--host 0.0.0.0` to open the
console from another machine.

## Running a server by hand

These are the steps `bun run try` performs, run from the repository root:

```bash
# 1. Generate migrations and keys from a schema folder.
bun src/cli.ts init src/schema

# 2. Put the two printed secrets in .env, and allow the console's origin.
#    init also prints the fingerprint (srs1:…) that clients pin.
cat >> .env <<'END'
OPAQUE_SERVER_SETUP=<printed by init>
SRS_SERVER_KEYS=<printed by init>
SRS_CORS_ORIGINS=http://127.0.0.1:5735
END

# 3. Start the server (it listens on port 5734).
bun src/cli.ts serve

# 4. In another terminal, start the console and open http://127.0.0.1:5735.
bun src/cli.ts console
```

`init` writes `.srs/migrations/`, `.srs/config.json` and `.srs/types.ts`, and
never replaces keys that are already set. `serve` refuses to start when the
schemas no longer match the recorded fingerprint, so run `init` again after a
schema change. `.env.example` lists every setting; [Deployment](../operations/deployment.md) explains
them. `.env` is git-ignored: never commit it.

## Commands

For developing the library itself:

```bash
# write a migration for any schema change
bun run db:generate

# apply migrations
bun run db:migrate

# reset the development database and migration baseline
bun run db:reset

# run all tests (`bun run test` generates the migrations first; plain `bun test`
# needs `bun run db:generate` once, because .migrations is git-ignored)
bun test

# type-check
bun run typecheck

# check the API reference builds without warnings, and the book's paths,
# scripts and commands against the repository (scripts/check-book.ts)
bun run docs:check

# run the API server with watch mode
bun run dev

# run the API server once
bun run start
```

## Database and migrations
The database file is `DB_PATH` (default `.db`). `bun run db:generate` writes a
migration into `.migrations/<timestamp>_<name>/migration.sql` and records what
the database now contains in `.migrations/schema-state.json`. Applied migrations
are immutable. Do not edit the generated files by hand.

`bun run db:generate`:

1. loads and builds the schema;
1. compares the tables, triggers and views with the recorded state;
1. writes a migration with the difference, or nothing if there is none:
  new tables are created, a changed table is rebuilt keeping the rows of the
  columns it still has, and removed tables are dropped;
1. drops and recreates views and triggers around any table change, because
  SQLite checks them when a table is renamed;
1. updates the recorded state.

`bun run db:migrate` applies the migrations not yet recorded in the `__migrations`
table. Each runs in one transaction with foreign keys off, so rebuilding a
table does not cascade deletes into its children.

Running it twice with unchanged schemas must not create a second migration.

`bun run db:migrate` applies pending migrations. Running it twice must succeed.

`bun run db:reset` removes the development database and migration baseline. Use
it only when you intentionally want to rebuild from scratch.

### Foreign keys
SQLite disables foreign-key enforcement unless it is enabled per connection.
The application enables it in `src/helper/loadDb.ts`:

```sql
PRAGMA foreign_keys = ON
```

The test harness does the same after connecting. Without it, `ON DELETE SET NULL`, `ON DELETE RESTRICT`, and owner-to-user checks would not run.

## Tests
```bash
bun test
```

The suite includes:

- schema building, relation derivation, views, custom DDL, and migrations;
- idempotent generation and migration application;
- `x-exposed` behavior for tables, columns, relations, and join tables;
- owner column injection, user foreign key, index, validation, and
  `ON DELETE SET NULL`;
- JSON:API documents, queries, writes, `HEAD`, and `OPTIONS`;
- OPAQUE registration, login, sessions, unknown users, expiry, replay, and
  keypair freshness;
- auth route validation and hidden key status;
- access control: visibility, sharing, roles, inheritance, audit, and signing;
- the browser-safe client: auto-login, storage, expiry, signed requests, and
  portability.

Most `spec/` tests create an in-memory Turso database, apply every migration in
sorted order, build the schema, and call the Hono app through
`app.request(...)`. `spec/helpers/test-server.ts` provides the harness;
`spec/helpers/auth-client.ts` provides OPAQUE client helpers.

Tests do not use the development `.db` file, so they can run while the dev
server is open.

### The Rust native module
`bun run build:native` builds `crates/srs-native` in release mode and copies it
into `native/`, named for the platform and architecture, where
`src/native/index.ts` loads it. Nothing depends on it yet: without it, SRS runs
on TypeScript alone, and `spec/native.test.ts` and
`spec/native-protocol.test.ts` skip their cases. With
`SRS_NATIVE_REQUIRED=1`, as in CI, a missing module fails the test. The cases
check the module against the TypeScript code and the protocol fixtures. The
module loads in Bun and in Node.

`SRS_IMPL_PROTOCOL=rust bun run test` runs every test with the server on the
Rust protocol, and `SRS_IMPL_SCHEMA=rust bun run test` with the Rust schema
engine, `SRS_IMPL_QUERY=rust` and `SRS_IMPL_ACCESS=rust` with the Rust query
compiler and access decisions, `SRS_IMPL_STORE=rust` with Rust owning the
database; any of them can be set together, and
`SRS_IMPL_STORE=rust bun run test:remote --stub` runs the conformance suites
through the Rust remote client.
`spec/native-schema.test.ts` and `spec/native-query.test.ts` compare the two
implementations.

`bun run build:server` bundles the console page's script into
`native/console-app.js`, builds the Rust server (`crates/srs-server`), which
embeds it, and copies the `srs` program into `native/` as
`srs.<platform>-<arch>`. A program built by `cargo` alone has no console page
and says so. On Linux on
x86-64 it is a static binary, which needs the musl target
(`rustup target add x86_64-unknown-linux-musl`) and musl's C compiler,
`musl-gcc` (the `musl-tools` package). The program uses the mimalloc
allocator, since musl's own is slow for a server; it is the crate's default
`mimalloc` feature, which an app embedding the library turns off. The HTTP cases run against
it when `SRS_CONFORMANCE_SERVER` names it:

```bash
bun run build:server
SRS_CONFORMANCE_SERVER="$PWD/native/srs.linux-x64" bun test spec/conformance.test.ts -t 'conformance: http'
SRS_CONFORMANCE_SERVER="$PWD/native/srs.linux-x64" bun run test:remote --stub
SRS_RUST_SERVER="$PWD/native/srs.linux-x64" bun test spec/rust-server.test.ts
```

`spec/rust-server.test.ts` runs the program's bearer transport, metrics,
backups, `import`, `publish`, the console page in headless Chrome, and the
other commands; it skips unless `SRS_RUST_SERVER` names it.

`bun run bench` compares the TypeScript server, the TypeScript server with
every `SRS_IMPL_*` set to `rust`, and the Rust program on one project and one
seeded database (`scripts/bench.ts`). It loads the bearer transport with
`oha` (`cargo install oha`) and times the Noise transport through the secure
client, and writes the medians to `bench-results.md`, which is not committed.
On Linux it runs the server and the load on different cores.

`bun run build:wasm` builds the protocol as WebAssembly into `wasm/`, and
`spec/protocol-wasm.test.ts` runs every protocol case through it
(`SRS_WASM_REQUIRED=1` makes a missing build fail).

### The Rust crates
`cargo test --workspace` runs the Rust tests, including
`crates/srs-protocol/tests/conformance.rs`, which runs every case in
`conformance/protocol/` against the Rust protocol and fails if any case is
not built or does not pass, and `crates/srs-server/tests/device.rs`, which
checks the device store ([SRS on a device](../requirements/device.md)).

### The sample app
`apps/sample` is its own Cargo workspace and Bun package, outside the root
ones. Its check needs Chrome and, on Linux, the webview's libraries (the
`libwebkit2gtk-4.1-dev`, `librsvg2-dev` and `libayatana-appindicator3-dev`
packages):

```bash
cd apps/sample
bun install
bun run typecheck
bun run check                                   # the screens in headless Chrome
cargo build --manifest-path src-tauri/Cargo.toml # the desktop app
bun tauri dev                                    # run it in a window
```

`bun run check` builds the screens into `dist/`, starts `bridge/` on a fresh
data folder, and drives the screens in headless Chrome (`CHROME` names
another Chrome); it restarts the bridge to check the data is kept. The Android
build needs the Android SDK and NDK, so CI makes it: the `sample-android` job
runs `bun tauri android init`, `bun tauri icon app-icon.png` and
`bun tauri android build --debug --apk`, and keeps the APK as the run's
`srs-sample-android` artifact.

### Against Turso Cloud
`bun run test:remote` runs the conformance suites (protocol, schema, query,
access and HTTP) against a scratch Turso database instead of embedded ones.
Schema cases also apply every statement they build, so Turso must accept the
SQL SRS generates. HTTP cases start the server with `SRS_DATABASE_URL`.

```bash
turso db create srs-test
export SRS_TEST_DATABASE_URL="$(turso db show srs-test --url)"
export SRS_TEST_DATABASE_TOKEN="$(turso db tokens create srs-test)"
bun run test:remote
```

The database is emptied before every case, so use it for nothing else. The
tests mark it with a `_srs_test_scratch` table the first time and refuse a
database that holds anything without that mark: naming a real database by
mistake stops the run and leaves it as it was
(`spec/helpers/test-database.ts`, `spec/test-database.test.ts`).

`bun run test:remote --stub` runs the same cases against
`spec/helpers/turso-stub.ts`, a local server speaking Turso's protocol over an
embedded file. It checks the remote code path, including the server
processes, where Turso Cloud cannot be reached, but not Turso's own SQL engine.

CI runs `--stub` on every push and pull request, and the run against Turso
Cloud on pushes to `main` and on tags, one at a time, with the repository
secrets `SRS_TEST_DATABASE_URL` and `SRS_TEST_DATABASE_TOKEN`
(`.github/workflows/ci.yml`).

### Adding auth coverage
Use the helpers instead of reimplementing OPAQUE:

```ts
import { login, register } from './helpers/auth-client.ts'

const { userId } = await register(app, {
  username: 'alice',
  // email is optional and not part of registration
  password: 'correct horse battery staple',
})

const { sessionKey, finish } = await login(app, {
  username: 'alice',
  password: 'correct horse battery staple',
})
```

For expiry and purge tests, update `key.expires_at` directly through the test
row database.

## Releasing
A release is a task done ([Roadmap](../delivery/roadmap.md)): its version in `package.json`,
an entry `## v<version>: <task>` in `CHANGELOG.md`, and a tag.

```bash
bun run test:remote            # with the scratch database settings
bun run check:package
git tag v0.7.3
git push origin v0.7.3
```

Projects install SRS from GitHub by that tag (`bun add
github:consoleillusion/srs#v0.7.3`); it is not published to npm (D066).
Pushing the tag runs CI (`.github/workflows/ci.yml`), the run against Turso
Cloud included, which needs the repository secrets `SRS_TEST_DATABASE_URL`
and `SRS_TEST_DATABASE_TOKEN`. The same tag builds the design book and
attaches it to the GitHub release (`.github/workflows/release.yml`).

## Adding a schema
1. Add `src/schema/<name>.yaml` holding a JSON Schema object.
1. Use a unique `title`; it becomes the snake\_case table name.
1. Declare relations under `x-relations`.
1. Run `bun run db:generate`.
1. Inspect the generated migration.
1. Run `bun run db:migrate`.
1. Add seed and API tests if the resource should be user-visible.

The generator injects `id`, `updated_at`, and `owner`, so do not add them unless
you need explicit control.

### Hiding a resource or field
Set `"x-exposed": false` on the table, property, or relation. Hidden targets
automatically hide relations that point at them. Hidden resources are absent
from the catalog, views, queries, mutations, and generic routes.

The `key` table is hidden this way. If you add another hidden table, expose it
through a dedicated service and route in `src/server/app/index.ts`, before the generic
`/:type` routes.

## Server startup
`src/server/index.ts`:

1. loads `.env`;
1. requires `OPAQUE_SERVER_SETUP`;
1. builds the schema from all system and user schemas;
1. opens the Turso database with foreign keys enabled;
1. creates the Hono app with the built schema, row database, and OPAQUE setup;
1. serves it on `PORT` (default `5734`).

`createApp` accepts an optional `opaqueServerSetup`. Without it, auth routes are
not registered, which keeps auth-free unit tests simple.

## Conventions
- JSON Schema is the source of truth.
- Table and column names are snake\_case.
- IDs are UUIDv7 blobs, exposed as canonical strings.
- Every table has `id`, `updated_at`, and `owner`.
- Generated files are not edited by hand.
- Applied migrations are immutable.
- Auth state is persisted in the key table; no in-memory sessions.
- Auth success bodies are plain JSON; errors use JSON:API.
- Owner references must be users, never groups.
- `key.user` uses `RESTRICT` to preserve key attribution.
- `owner` uses `SET NULL` to preserve rows when a user is deleted.

## Troubleshooting
### `OPAQUE_SERVER_SETUP is required`
Add the variable to `.env` and restart the server.

### Database is locked
The dev server holds the development `.db` file. Tests use `:memory:` and do
not touch it. If you run migration commands while the dev server is open, stop
the server first.

### A migration did not change
Custom DDL only generates a migration when its hash changes. Confirm that the
generated SQL actually differs. Applied migrations are never rewritten.

### Foreign keys are not enforced
Check that the connection executed `PRAGMA foreign_keys = ON`. The app does this
in `loadDb.ts`; custom connections must do it themselves.

### Login always returns 401
Check that:

- the registration flow finished successfully;
- the key row still exists and has not expired;
- the client uses the same password and OPAQUE state;
- `OPAQUE_SERVER_SETUP` did not change between registration and login.

Changing the server setup invalidates existing registration records.

