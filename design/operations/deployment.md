---
style: ste
summary: >
  How to run SRS in production: one process, its settings, a reverse proxy, backups, and restore.
links: [existing-databases]
---

# Deployment

Status: **Implemented**.

How to run SRS in production: one process, its settings, a reverse proxy,
backups, and restore.

## As a dependency
In a project of its own, SRS is installed from GitHub by its version tag, and
the command is `bunx srs`. SRS is not published to npm (D066). From an empty
folder:

```bash
bun init -y
bun add github:consoleillusion/srs#v0.7.3
mkdir schemas                  # one JSON Schema file per table, e.g. schemas/note.yaml
bunx srs init schemas          # prints OPAQUE_SERVER_SETUP and SRS_SERVER_KEYS
# put the two printed lines in .env, then:
bunx srs serve
```

`scripts/check-package.ts` (`bun run check:package`) runs these steps against
the package as it would be installed, in a new empty folder: it packs the
package, installs the archive, initialises a schema, starts `bunx srs serve`,
and registers, writes and reads through `srs/client`. CI runs it
on every push.

## As one program
The Rust server (`crates/srs-server`) is the same server as one program,
`srs`, with no Bun and no other files. Each release carries it for Linux on
x86-64 as `srs-<version>-linux-x86_64`, a static binary; `bun run
build:server` builds it from the repository. It reads the same settings and
`.env` file, and has the `init`, `serve`, `migrate`, `backup`, `restore`,
`rotate-keys`, `verify-signatures`, `import`, `publish`, `console` and
`health` commands:

```bash
mkdir schemas                  # one JSON Schema file per table, e.g. schemas/note.yaml
./srs init schemas             # prints OPAQUE_SERVER_SETUP and SRS_SERVER_KEYS
# put the two printed lines in .env, then:
./srs serve
```

`Containerfile.rust` builds an image holding only that binary, run the same
way as the Bun image below (`srs health` is its health check):

```bash
bun run build:server
podman build -t srs-rust -f Containerfile.rust .
podman run -p 5734:5734 --userns=keep-id \
  -v "$PWD":/project:ro,z -v srs-data:/data -v srs-backups:/backups srs-rust
```

Its `init` writes the same `.srs` folder as `bunx srs init`, so a project can
move between the two. The serverless handler is only in the TypeScript
package.

## One process per database
The database file is locked by the process that opens it. A second process on
the same file, including the `backup` command, fails to start rather than risk
corrupting it. Run one SRS instance per database; scale a single instance
up rather than out. The container image declares `/data` and `/backups` as
volumes for this reason.

## Container
The image is built from `Containerfile`. In this repository, with the chat
template as the project:

```bash
bun run cli -- init templates/chat     # writes .srs/ and prints the settings
# put the printed OPAQUE_SERVER_SETUP and SRS_SERVER_KEYS lines in .env
podman build -t srs .
podman run -p 5734:5734 --userns=keep-id \
  -v "$PWD":/project:ro,z -v srs-data:/data -v srs-backups:/backups srs
```

For a project of your own, run `init` and the `run` command in the project
folder, and point the build at the SRS checkout:
`podman build -t srs -f /path/to/srs/Containerfile /path/to/srs`.

- `-v "$PWD":/project` is required: it gives the container your schema files,
  the `.srs/` folder written by `init`, and `.env`, which the server reads from
  there. Without it the container has no project and stops with
  `Nothing is mounted at /project`.
- `:z` relabels the mount so the container may read it on SELinux systems
  (Fedora, RHEL), and `--userns=keep-id` runs the server as your own user under
  rootless Podman, so it can read the files you own. Without them the server
  stops with `Cannot read /project/.srs/config.json`. Docker takes the same
  command without `--userns=keep-id`.
- `srs-data` and `srs-backups` are named volumes that keep the database and
  backups when the container is replaced.

The image runs as a non-root user, sets `DB_PATH=/data/srs.db` and
`SRS_BACKUP_DIR=/backups`, reports health through `/readyz`, and shuts down
cleanly on `SIGTERM` (`podman stop`).

## Serverless, with a remote database
On a platform with no long-running process and no local disk, such as Vercel,
SRS runs as a request handler (`srs/serverless`) over a remote Turso database,
on the bearer transport over the platform's HTTPS (D059).

```bash
bun src/cli.ts init schemas              # also writes .srs/schemas.json
export SRS_DATABASE_URL='libsql://<database>.turso.io'
export SRS_DATABASE_TOKEN='<token>'      # turso db tokens create <database>
bun src/cli.ts migrate                   # before each deploy that changes schemas
```

```ts
// In an Astro site: src/pages/api/[...path].ts
import schemas from '../../../.srs/schemas.json'
import { createHandler } from 'srs/serverless'
const handle = await createHandler({ schemas, basePath: '/api' })
export const ALL = ({ request }: { request: Request }) => handle(request)
```

Set `SRS_DATABASE_URL`, `SRS_DATABASE_TOKEN`, `OPAQUE_SERVER_SETUP` and, if
the site is on another origin, `SRS_CORS_ORIGINS` in the platform's
environment. A serverless request has no socket address, so set
`SRS_TRUSTED_PROXY_HOPS=1` for the rate limit to count each client by the
address the platform puts in `X-Forwarded-For`. The handler runs on Node as
well as Bun. `backup` refuses a remote database: Turso keeps its own backups.

SRS makes every row's uuid itself, as 16 bytes, so rows look the same in the
embedded and the remote database; Turso Cloud's `uuid7()` returns text. When
the connection to the remote database drops (a closed socket, common after a
serverless function sleeps), a read runs again on a new connection, and a
transaction that had not reached `COMMIT` runs again from the start. A drop
during `COMMIT` is reported as an error rather than retried, since the
write may have been saved.

The handler serves the API under `basePath`. Clients address and sign the
full path, `/api/question/…` in this example, and every link and `Location`
header the server returns includes it. `createServerApp` takes the same
`basePath` option for a site that runs SRS in its own process.

### Loading the remote database: publish
Copying data into a hosted database row by row is slow, and fails when the
connection drops. `publish` builds the database in a local file instead,
checks it, and uploads it whole as a new Turso database (`src/publish.ts`,
`spec/publish.test.ts`):

```bash
export OPAQUE_SERVER_SETUP='<the deployed site's value>'
export SRS_OWNER_PASSWORD='<the owner's password>'
bun src/cli.ts publish techstudy --owner paul --data documents
```

1. It stops before building anything if the Turso CLI is not logged in, or if
   a Turso database of that name exists and has tables. An empty one, left
   by a failed upload, may be replaced.
1. It builds `<database>.db` (or `--file`) from `.srs/migrations`.
1. It registers the owner with `OPAQUE_SERVER_SETUP`. That must be the value
   the site runs with, or the owner cannot log in there.
1. It loads the rows, from one of two sources:
   - `--from <file.db>` copies an SQLite or Turso file whose tables match the
     schemas, as `import --data` does ([Existing databases](../architecture/existing-databases.md)).
   - `--data <folder>` posts every JSON:API document in the folder's `.json`
     files, in file-name order, as the owner. Each goes through the API, so
     schemas, relations and access rules check every row. A document the API
     refuses stops the build and names the file; nothing is left behind.
1. It checks the file (`integrity_check`, `foreign_key_check`) and leaves it
   in WAL mode with an empty log, as `turso db import` requires.
1. It uploads with `turso db import`, then counts the rows in Turso. When they
   do not match, it removes the empty database a failed upload leaves,
   waits a minute, and tries again, three times at most. A database holding
   some rows is reported, never removed.
1. It prints the URL and a new token for `SRS_DATABASE_URL` and
   `SRS_DATABASE_TOKEN`.

`--no-upload` stops after step 5. `SRS_TURSO_CLI` names another command to run
in place of `turso`; the tests use a stand-in (`spec/helpers/fake-turso.ts`).
The Rust program does the same with `srs publish`, registering the owner with
its own OPAQUE client; `SRS_PUBLISH_WAIT_SECONDS` sets its wait between
upload attempts (default 60).

## Settings
All settings are environment variables. `.env.example` lists them with
defaults.

| **Variable** | **Default** | **Meaning** |
| --- | --- | --- |
| `DB_PATH` |  |  |
| `.db` |  |  |
| Database file |  |  |
| `PORT` |  |  |
| `5734` |  |  |
| Listening port |  |  |
| `MIGRATE_ON_START` |  |  |
| `true` |  |  |
| `false` to apply migrations yourself |  |  |
| `OPAQUE_SERVER_SETUP` |  |  |
| none |  |  |
| Server key for built-in accounts; losing or changing it locks every built-in user out |  |  |
| `SRS_SERVER_KEYS` |  |  |
| none |  |  |
| Server key bundle for the Noise transport (`srs-keys-v1:` and 64 secret bytes). Changing it breaks every client pinned to its fingerprint |  |  |
| `SRS_PREVIOUS_SERVER_KEYS`, `SRS_KEY_TRANSITION` |  |  |
| none |  |  |
| Set together by the `rotate-keys` command during a key rotation; remove both after the stop date |  |  |
| `SRS_DATABASE_URL` |  |  |
| none |  |  |
| A remote Turso database (`libsql://…`); unset means the embedded file at `DB_PATH` |  |  |
| `SRS_DATABASE_TOKEN` |  |  |
| none |  |  |
| The remote database's access token |  |  |
| `SRS_TRANSPORT` |  |  |
| `noise` |  |  |
| `noise` serves everything through the encrypted channel and needs `SRS_SERVER_KEYS`; `bearer` serves routes directly and needs TLS |  |  |
| `SRS_RETAIN_READS` |  |  |
| `false` |  |  |
| `true` keeps the signature of every signed read in the audit log, not only reads a resource lists in `x-access.signed` |  |  |
| `SRS_ALLOW_RESET` |  |  |
| `true` |  |  |
| `false` turns off admin password resets; a forgotten password then means a new account |  |  |
| `SRS_ADMINS` |  |  |
| none |  |  |
| Usernames that always hold the `admin` role |  |  |
| `SRS_MAX_BODY_BYTES` |  |  |
| `1048576` |  |  |
| Largest accepted request body |  |  |
| `SRS_RATE_LIMIT_PER_MINUTE` |  |  |
| `600` |  |  |
| Requests per client address per minute; `0` turns it off |  |  |
| `SRS_TRUSTED_PROXY_HOPS` |  |  |
| `0` |  |  |
| Reverse proxies in front of the server |  |  |
| `SRS_CORS_ORIGINS` |  |  |
| none |  |  |
| Comma-separated browser origins allowed to call the API; `*` allows any |  |  |
| `SRS_LOG` |  |  |
| `true` |  |  |
| `false` turns off the JSON request log |  |  |
| `SRS_BACKUP_DIR` |  |  |
| none |  |  |
| Folder for scheduled backups; unset means no backups |  |  |
| `SRS_BACKUP_INTERVAL_HOURS` |  |  |
| `24` |  |  |
| Time between backups |  |  |
| `SRS_BACKUP_KEEP` |  |  |
| `7` |  |  |
| Newest backups to keep |  |  |
| `SRS_IMPL_SCHEMA` |  |  |
| `ts` |  |  |
| `rust` loads schema files, builds tables and views and plans migrations with the Rust schema engine through the native module, which must be built with `bun run build:native`; the server does not start without it |  |  |
| `SRS_IMPL_QUERY` |  |  |
| `ts` |  |  |
| `rust` parses list queries and writes the SQL that reads rows with the Rust query compiler; the SQL still runs in TypeScript. Needs the native module |  |  |
| `SRS_IMPL_ACCESS` |  |  |
| `ts` |  |  |
| `rust` writes the access conditions (owner, visibility, share, role and inheritance) and the role checks in Rust. Needs the native module |  |  |
| `SRS_IMPL_STORE` |  |  |
| `ts` |  |  |
| `rust` opens the embedded file (`DB_PATH`) and connects to a remote Turso database (`SRS_DATABASE_URL`) through Rust, so the server reaches the database only through the native module |  |  |
| `SRS_IMPL_PROTOCOL` |  |  |
| `ts` |  |  |
| `rust` runs the protocol (Noise handshake, envelopes, replay window, account messages and signatures) in Rust through the native module, which must be built with `bun run build:native`; the server does not start without it |  |  |

The server refuses to start without `OPAQUE_SERVER_SETUP`, and, in the
`noise` transport, without `SRS_SERVER_KEYS`.

## Behind a reverse proxy
Terminate TLS at the proxy and set `SRS_TRUSTED_PROXY_HOPS` to the number of
proxies in front of SRS (1 for a single proxy). SRS then takes the client
address from the matching entry of `X-Forwarded-For`, counted from the right,
so a client cannot choose its own address by sending the header. With the
default of `0`, every request is attributed to the socket peer, which behind a
proxy is the proxy itself: all users would then share one rate-limit and one
login-throttle bucket.

The proxy should also set its own request timeouts and strip any
`X-Forwarded-For` it did not add.

## Request limits and headers
- Bodies larger than `SRS_MAX_BODY_BYTES` get `413` with a JSON:API error; the
  socket layer refuses them before they are read.
- Every response carries the standard security headers.
- Without `SRS_CORS_ORIGINS`, no CORS headers are sent, so browsers allow only
  same-origin use. Sessions are bearer tokens in the `Authorization` header, not
  cookies, so cross-site request forgery does not apply; CORS is the only
  browser gate.
- Requests over the rate limit get `429` with `Retry-After`. The limit is held
  in memory per process. Login and registration have separate limits that are
  stored in the database.

## Health and logs
- `GET /healthz` answers while the process is up.
- `GET /readyz` also runs a query and answers `503` if the database does not
  respond.
- Each request writes one JSON line to standard output: time, request id,
  method, path (no query string), status, duration in milliseconds, and user id.
  The `X-Request-Id` request header is reused when it is a short token;
  otherwise one is generated, and it is returned on the response.
- On `SIGTERM` or `SIGINT` the server stops accepting connections, finishes
  in-flight requests, and closes the database.

## Backups
Set `SRS_BACKUP_DIR` and SRS writes a consistent copy of the live database every
`SRS_BACKUP_INTERVAL_HOURS`, keeps the newest `SRS_BACKUP_KEEP`, and logs
`{"event":"backup"}` or `{"event":"backup_failed"}`. A backup is taken at startup
only when the newest one is older than the interval.

Each backup is written under a temporary name, opened, checked with
`PRAGMA integrity_check`, confirmed to hold the system tables, and only then
renamed into place, so the folder never contains a half-written file. Copy the
folder off the machine; a backup beside the database does not survive losing the
disk.

With the server stopped, the `backup <file>` command writes one verified copy by hand.

## Restore
```bash
# stop the server first
bun src/cli.ts restore /backups/srs-2026-11-24T07-41-06.218Z.db --force
# start the server
```

`restore` verifies the backup, copies it beside the database, verifies the copy,
and swaps it in with one rename. It refuses without `--force` when a database
already exists. Because the database is locked while the server runs,
restoring into a running server fails instead of corrupting it.

Test a restore before you need one: restore the latest backup on a spare machine
and query it.

Back up `OPAQUE_SERVER_SETUP` separately in a secret store. A database restored
without it cannot log built-in users in.
