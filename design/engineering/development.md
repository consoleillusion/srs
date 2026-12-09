---
style: ste
summary: >
  How to work on SRS: the prerequisites, the CLI, a trial server, the
  development commands, migrations, the tests, the Rust builds, the sample
  app, Turso Cloud tests, the design book, releases, schemas, startup,
  conventions and troubleshooting.
links: [migrations, console, existing-databases, operations, lifecycle#server-key-rotation, deployment, device, roadmap, documentation]
---

# Development

Status: **Implemented**.

## Prerequisites

- Bun 1.4 or newer.
- A writable folder for the SQLite database.
- For the Rust work only, a Rust toolchain (`cargo`).
- For the WebAssembly build, also the target `wasm32-unknown-unknown` and the
  `wasm-bindgen` command at the version in `Cargo.lock`
  (`cargo install wasm-bindgen-cli --version 0.2.130`).

## Running the CLI

In this repository, you run the CLI as `bun src/cli.ts <command>`. When SRS is
a dependency of another project, the CLI is `bunx srs <command>`. The book
names commands by their name alone (`init`, `serve`, `console`). The CLI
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
`src/schema`. It starts the server and the browser console
([Console](../requirements/console.md)), with each one set up for the other.
It prints a link to open. It keeps keys, data and migrations in `.try/`.
Delete that folder to start again. Add `--host 0.0.0.0` to open the console
from another machine.

## Running a server by hand

These are the steps of `bun run try`. Run them from the repository root:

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

`init` writes `.srs/migrations/`, `.srs/config.json` and `.srs/types.ts`. It
never replaces keys that are already set. `serve` does not start when the
schemas no longer match the recorded fingerprint. Thus run `init` again after
a schema change. `.env.example` lists every setting, and
[Deployment](../operations/deployment.md) explains them. Git ignores `.env`:
never commit it.

## Commands

For work on the library itself:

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
migration into `.migrations/<timestamp>_<name>/migration.sql`. It records what
the database now contains in `.migrations/schema-state.json`. Applied
migrations do not change. Do not edit the generated files by hand.

`bun run db:generate` does these steps:

1. It loads and builds the schema.
2. It compares the tables, triggers and views with the recorded state.
3. It writes a migration with the difference, or nothing if there is none.
4. It drops and creates again the views and triggers around a table change.
5. It updates the recorded state.

At step 3, the migration creates new tables. It rebuilds a changed table and
keeps the rows of the columns that the table still has. It drops removed
tables. Step 4 is necessary because SQLite checks views and triggers when it
renames a table.

`bun run db:migrate` applies the migrations that the `__migrations` table does
not record yet. Each migration runs in one transaction with foreign keys off.
Thus a table rebuild does not cascade deletes into its children.

With unchanged schemas, a second run of `bun run db:generate` must not create
a second migration.

`bun run db:migrate` applies pending migrations. A second run must succeed.

`bun run db:reset` removes the development database and the migration
baseline. Use it only when you want to rebuild from nothing.

### Foreign keys

SQLite does not enforce foreign keys, unless each connection turns them on.
The application turns them on in `src/helper/loadDb.ts`:

```sql
PRAGMA foreign_keys = ON
```

The test harness does the same after it connects. Without it,
`ON DELETE SET NULL`, `ON DELETE RESTRICT` and the owner-to-user checks do
not run.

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

Most `spec/` tests do these steps:

1. Create an in-memory Turso database.
2. Apply every migration in sorted order.
3. Build the schema.
4. Call the Hono app through `app.request(...)`.

`spec/helpers/test-server.ts` gives the harness.
`spec/helpers/auth-client.ts` gives the OPAQUE client helpers.

The tests do not use the development `.db` file, so they can run while the
development server is open.

### The Rust native module

`bun run build:native` builds `crates/srs-native` in release mode. It copies
the module into `native/`, with the platform and architecture in its name.
`src/native/index.ts` loads it from there.

Nothing depends on the module yet. Without it, SRS runs on TypeScript alone,
and `spec/native.test.ts` and `spec/native-protocol.test.ts` skip their cases.
With `SRS_NATIVE_REQUIRED=1`, as in CI, a missing module causes a test
failure. The cases check the module against the TypeScript code and the
protocol fixtures. The module loads in Bun and in Node.

These settings run every test with a Rust piece:

- `SRS_IMPL_PROTOCOL=rust bun run test`: the Rust protocol.
- `SRS_IMPL_SCHEMA=rust bun run test`: the Rust schema engine.
- `SRS_IMPL_QUERY=rust`: the Rust query compiler.
- `SRS_IMPL_ACCESS=rust`: the Rust access decisions.
- `SRS_IMPL_STORE=rust`: Rust owns the database.

You can set any of them together.
`SRS_IMPL_STORE=rust bun run test:remote --stub` runs the conformance suites
through the Rust remote client. `spec/native-schema.test.ts` and
`spec/native-query.test.ts` compare the two implementations.

`bun run build:server` does these steps:

1. It bundles the script of the console page into `native/console-app.js`.
2. It builds the Rust server (`crates/srs-server`), which embeds the script.
3. It copies the `srs` program into `native/` as `srs.<platform>-<arch>`.

A program that `cargo` builds alone has no console page, and it says so.

On Linux on x86-64, the program is a static binary. It needs the musl target
(`rustup target add x86_64-unknown-linux-musl`) and musl's C compiler,
`musl-gcc` (the `musl-tools` package). The program uses the mimalloc
allocator, because musl's own allocator is slow for a server. mimalloc is the
default `mimalloc` feature of the crate. An app that embeds the library turns
it off.

The HTTP cases run against the program when `SRS_CONFORMANCE_SERVER` names
it:

```bash
bun run build:server
SRS_CONFORMANCE_SERVER="$PWD/native/srs.linux-x64" bun test spec/conformance.test.ts -t 'conformance: http'
SRS_CONFORMANCE_SERVER="$PWD/native/srs.linux-x64" bun run test:remote --stub
SRS_RUST_SERVER="$PWD/native/srs.linux-x64" bun test spec/rust-server.test.ts
```

`spec/rust-server.test.ts` runs these parts of the program: the bearer
transport, metrics, backups, `import`, `publish`, the console page in
headless Chrome, and the other commands. It skips unless `SRS_RUST_SERVER`
names the program.

`bun run bench` (`scripts/bench.ts`) compares three servers on one project and
one seeded database:

- the TypeScript server;
- the TypeScript server with every `SRS_IMPL_*` set to `rust`;
- the Rust program.

It loads the bearer transport with `oha` (`cargo install oha`). It times the
Noise transport through the secure client. It writes the medians to
`bench-results.md`, which is not committed. On Linux, it runs the server and
the load on different cores. `bun run bench:book` turns `bench-results.md` into
the generated chapter [Benchmark results](../benchmark/results.md) and its
charts (`scripts/bench-charts.ts`), which are not a source of truth.

`bun run build:wasm` builds the protocol as WebAssembly two times:

- The client build goes into `src/client/wasm/`, and you commit it. It uses
  the `wasm-release` profile, which is small, and it has no conformance runner.
- The test build goes into `wasm/`, which is not committed. It has the
  conformance runner: `spec/protocol-wasm.test.ts` runs every protocol case
  through it. `SRS_WASM_REQUIRED=1` makes a missing test build fail.

After a change to `crates/srs-protocol` or `crates/srs-protocol-wasm`, run
`bun run build:wasm` and commit `src/client/wasm/`. If you do not,
`spec/client-protocol.test.ts` fails, because the committed build records a
hash of the Rust source (`scripts/protocol-source-hash.ts`).

### The Rust crates

`cargo test --workspace` runs the Rust tests. They include these tests:

- `crates/srs-protocol/tests/conformance.rs` runs every case in
  `conformance/protocol/` against the Rust protocol. It fails if a case is not
  built or does not pass.
- `crates/srs-server/tests/device.rs` checks the device store
  ([SRS on a device](../requirements/device.md)).

### The sample app

`apps/sample` is a Cargo workspace and a Bun package of its own, outside the
root ones. Its check needs Chrome. On Linux, it also needs the libraries of
the webview: the `libwebkit2gtk-4.1-dev`, `librsvg2-dev` and
`libayatana-appindicator3-dev` packages.

```bash
cd apps/sample
bun install
bun run typecheck
bun run check                                   # the screens in headless Chrome
cargo build --manifest-path src-tauri/Cargo.toml # the desktop app
bun tauri dev                                    # run it in a window
bun tauri build                                  # installers for this system
```

`bun run check` does these steps:

1. It builds the screens into `dist/`.
2. It starts `bridge/` on a new data folder.
3. It drives the screens in headless Chrome.
4. It restarts the bridge and checks that the data is still there.

`CHROME` names another Chrome. `bun tauri build` makes the installers for
the system that it runs on, in `src-tauri/target/release/bundle/`.
`apps/sample/README.md` lists them for each system, and tells you about
signing. The Android build needs the Android SDK and
NDK, so CI makes it. The `sample-android` job runs `bun tauri android init`,
`bun tauri icon app-icon.png` and `bun tauri android build --debug --apk`. It
keeps the APK as the `srs-sample-android` artifact of the run.

### Against Turso Cloud

`bun run test:remote` runs the conformance suites (protocol, schema, query,
access and HTTP) against a scratch Turso database, instead of embedded ones.
Schema cases also apply every statement that they build, so Turso must accept
the SQL that SRS generates. HTTP cases start the server with
`SRS_DATABASE_URL`.

```bash
turso db create srs-test
export SRS_TEST_DATABASE_URL="$(turso db show srs-test --url)"
export SRS_TEST_DATABASE_TOKEN="$(turso db tokens create srs-test)"
bun run test:remote
```

The tests empty the database before every case, so use it for nothing else.
The first time, the tests mark it with a `_srs_test_scratch` table. They
refuse a database that holds anything without that mark. Thus if you name a
real database by mistake, the run stops, and the database stays as it was
(`spec/helpers/test-database.ts`, `spec/test-database.test.ts`).

`bun run test:remote --stub` runs the same cases against
`spec/helpers/turso-stub.ts`. The stub is a local server that speaks Turso's
protocol over an embedded file. It checks the remote code path, also the
server processes, where Turso Cloud is not available. It does not check
Turso's own SQL engine.

CI runs `--stub` on every push and pull request. CI runs the tests against
Turso Cloud on pushes to `main` and on tags, one at a time. These runs use the
repository secrets `SRS_TEST_DATABASE_URL` and `SRS_TEST_DATABASE_TOKEN`
(`.github/workflows/ci.yml`).

### Adding auth coverage

Use the helpers. Do not write OPAQUE again:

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

## The design book

The design book is the Markdown under `design/`.
[Developer documentation](../governance/documentation.md) gives its rules.

- `bun run design` runs `scripts/compile-pdf.sh`. The script writes
  `dist/srs.pdf` (light mode) and `dist/srs-dark.pdf` (dark mode).
- The script uses the installed `typst` command.
- It passes `~/.local/share/fonts/srs-brand` as a font path, so the logotype
  gets the brand fonts. Set `SRS_FONT_PATH` to use another folder.
- `TYPST_PACKAGE_PATH` names a folder of local Typst packages.
- `bun run docs:check` runs `scripts/check-book.ts` and
  `scripts/check-design.ts`. Add `--advice` to `bun scripts/check-design.ts`
  to also see the style advice.
- A link to another chapter names the file and the heading, as
  `../security/transport.md#server-keys`.

## Releasing

A release is a task that is done ([Roadmap](../delivery/roadmap.md)). It has
three parts: its version in `package.json`, an entry
`## v<version>: <task>` in `CHANGELOG.md`, and a tag.

```bash
bun run test:remote            # with the scratch database settings
bun run check:package
git tag v0.7.3
git push origin v0.7.3
```

Projects install SRS from GitHub by that tag
(`bun add github:consoleillusion/srs#v0.7.3`). SRS is not on npm (D066).

When you push the tag, CI runs (`.github/workflows/ci.yml`), with the run
against Turso Cloud. That run needs the repository secrets
`SRS_TEST_DATABASE_URL` and `SRS_TEST_DATABASE_TOKEN`. The same tag builds
the design book (`.github/workflows/release.yml`). A `v<major>.<minor>.0`
release carries the dark-mode PDF. A patch release does not carry a PDF.

## Adding a schema

1. Add `src/schema/<name>.yaml` with a JSON Schema object.
2. Give it a unique `title`.
3. Declare relations under `x-relations`.
4. Run `bun run db:generate`.
5. Examine the generated migration.
6. Run `bun run db:migrate`.
7. Add seed and API tests if users must see the resource.

The `title` becomes the snake\_case table name. The generator adds `id`,
`updated_at` and `owner`. Thus do not add them, unless you need explicit
control.

### Hiding a resource or field

Set `"x-exposed": false` on the table, property, or relation. A hidden target
also hides the relations that point at it. Hidden resources are absent from
the catalog, views, queries, mutations, and generic routes.

The `key` table is hidden in this way. If you add another hidden table, expose
it through a dedicated service and route in `src/server/app/index.ts`, before
the generic `/:type` routes.

## Server startup

`src/server/index.ts` does these steps:

1. It loads `.env`.
2. It requires `OPAQUE_SERVER_SETUP`.
3. It builds the schema from all system and user schemas.
4. It opens the Turso database with foreign keys on.
5. It creates the Hono app with the built schema, row database and OPAQUE
   setup.
6. It serves the app on `PORT` (default `5734`).

`createApp` accepts an optional `opaqueServerSetup`. Without it, `createApp`
does not register the auth routes. This keeps auth-free unit tests simple.

## Conventions

- JSON Schema is the source of truth.
- Table and column names are snake\_case.
- IDs are UUIDv7 blobs, exposed as canonical strings.
- Every table has `id`, `updated_at`, and `owner`.
- Nobody edits generated files by hand.
- Applied migrations do not change.
- The key table holds the auth state. There are no in-memory sessions.
- Auth success bodies are plain JSON. Errors use JSON:API.
- Owner references must be users, never groups.
- `key.user` uses `RESTRICT`, to keep the attribution of keys.
- `owner` uses `SET NULL`, to keep rows when someone deletes a user.

## Troubleshooting

### `OPAQUE_SERVER_SETUP is required`

Add the variable to `.env`. Then restart the server.

### Database is locked

The development server holds the development `.db` file. Tests use `:memory:`
and do not touch it. Stop the development server before you run migration
commands.

### A migration did not change

Custom DDL generates a migration only when its hash changes. Make sure that
the generated SQL is different. Applied migrations are never written again.

### Foreign keys are not enforced

Make sure that the connection executed `PRAGMA foreign_keys = ON`. The app
does this in `loadDb.ts`. Other connections must do it themselves.

### Login always returns 401

Make sure that these conditions are true:

- the registration flow finished successfully;
- the key row still exists and has not expired;
- the client uses the same password and OPAQUE state;
- `OPAQUE_SERVER_SETUP` did not change between registration and login.

A change to the server setup makes existing registration records invalid.
