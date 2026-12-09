---
style: ste
summary: >
  How to run SRS in production: as a dependency, as one program, in a
  container, or serverless with a remote database and `publish`. The settings,
  a reverse proxy, request limits, health checks, logs, backups and restore.
links: [existing-databases]
---

# Deployment

Status: **Implemented**.

This chapter tells you how to run SRS in production: one process, its
settings, a reverse proxy, backups, and restore.

## As a dependency

In a project of its own, you install SRS from GitHub by its version tag. The
command is `bunx srs`. SRS is not on npm (D066). Start from an empty folder:

```bash
bun init -y
bun add github:consoleillusion/srs#v0.7.3
mkdir schemas                  # one JSON Schema file per table, e.g. schemas/note.yaml
bunx srs init schemas          # prints OPAQUE_SERVER_SETUP and SRS_SERVER_KEYS
# put the two printed lines in .env, then:
bunx srs serve
```

`scripts/check-package.ts` (`bun run check:package`) runs these steps in a new
empty folder, against the package as an install gives it:

1. Pack the package.
2. Install the archive.
3. Initialise a schema.
4. Start `bunx srs serve`.
5. Register, write and read through `srs/client`.

CI runs it on every push.

## As one program

The Rust server (`crates/srs-server`) is the same server as one program,
`srs`, with no Bun and no other files. Each release carries it for Linux on
x86-64 as `srs-<version>-linux-x86_64`, a static binary. `bun run
build:server` builds it from the repository. It reads the same settings and
`.env` file. Its commands are `init`, `serve`, `migrate`, `backup`, `restore`,
`rotate-keys`, `verify-signatures`, `import`, `publish`, `console` and
`health`:

```bash
mkdir schemas                  # one JSON Schema file per table, e.g. schemas/note.yaml
./srs init schemas             # prints OPAQUE_SERVER_SETUP and SRS_SERVER_KEYS
# put the two printed lines in .env, then:
./srs serve
```

`Containerfile.rust` builds an image that holds only that binary. You run it as
you run the Bun image below. `srs health` is its health check:

```bash
bun run build:server
podman build -t srs-rust -f Containerfile.rust .
podman run -p 5734:5734 --userns=keep-id \
  -v "$PWD":/project:ro,z -v srs-data:/data -v srs-backups:/backups srs-rust
```

Its `init` writes the same `.srs` folder as `bunx srs init`. Thus you can move
a project between the two. Only the TypeScript package has the serverless
handler.

## One process per database

The process that opens the database file locks it. A second process on the
same file fails to start, so that it cannot corrupt the file. The `backup`
command is such a second process. Run one SRS instance for each database.
Scale a single instance up, not out. For this reason, the container image
declares `/data` and `/backups` as volumes.

## Container

`Containerfile` builds the image. In this repository, with the chat template as
the project:

```bash
bun run cli -- init templates/chat     # writes .srs/ and prints the settings
# put the printed OPAQUE_SERVER_SETUP and SRS_SERVER_KEYS lines in .env
podman build -t srs .
podman run -p 5734:5734 --userns=keep-id \
  -v "$PWD":/project:ro,z -v srs-data:/data -v srs-backups:/backups srs
```

For a project of your own, run `init` and the `run` command in the project
folder. Point the build at the SRS checkout:
`podman build -t srs -f /path/to/srs/Containerfile /path/to/srs`.

- `-v "$PWD":/project` is necessary. It gives the container your schema
  files, the `.srs/` folder that `init` writes, and `.env`. The server reads
  them from there. Without this mount, the container has no project, and it
  stops with `Nothing is mounted at /project`.
- `:z` relabels the mount, so the container can read it on SELinux systems
  (Fedora, RHEL).
- `--userns=keep-id` runs the server as your own user under rootless Podman,
  so it can read the files that you own.
- Without `:z` and `--userns=keep-id`, the server stops with
  `Cannot read /project/.srs/config.json`. Docker takes the same command
  without `--userns=keep-id`.
- `srs-data` and `srs-backups` are named volumes. They keep the database and
  the backups when you replace the container.

The image runs as a non-root user. It sets `DB_PATH=/data/srs.db` and
`SRS_BACKUP_DIR=/backups`, and it reports health through `/readyz`. It shuts
down cleanly on `SIGTERM` (`podman stop`).

## Serverless, with a remote database

Some platforms have no long-running process and no local disk, for example
Vercel. On such a platform, SRS runs as a request handler (`srs/serverless`)
over a remote Turso database. It uses the bearer transport over the platform's
HTTPS (D059).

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

Set these variables in the environment of the platform:
`SRS_DATABASE_URL`, `SRS_DATABASE_TOKEN`, `OPAQUE_SERVER_SETUP` and, if the
site is on another origin, `SRS_CORS_ORIGINS`.

A serverless request has no socket address. Thus set
`SRS_TRUSTED_PROXY_HOPS=1`, so that the rate limit counts each client by the
address that the platform puts in `X-Forwarded-For`. The handler runs on Node
and on Bun. `backup` refuses a remote database, because Turso keeps its own
backups.

SRS makes the uuid of every row itself, as 16 bytes. Thus rows look the same
in the embedded and the remote database. The `uuid7()` of Turso Cloud returns
text. The connection to the remote database can drop, for example when a
serverless function sleeps and the socket closes. Then SRS does these things:

- It runs a read again on a new connection.
- It runs a transaction again from the start, if the transaction did not reach
  `COMMIT`.
- It reports a drop during `COMMIT` as an error, and does not retry. The write
  can already be saved.

The handler serves the API under `basePath`. Clients address and sign the
full path, `/api/question/…` in this example. Every link and `Location`
header that the server returns includes the path. `createServerApp` takes the
same `basePath` option, for a site that runs SRS in its own process.

### Loading the remote database: publish

It is slow to copy data into a hosted database row by row, and the copy fails
when the connection drops. Instead, `publish` builds the database in a local
file, checks it, and uploads it whole as a new Turso database
(`src/publish.ts`, `spec/publish.test.ts`):

```bash
export OPAQUE_SERVER_SETUP='<the deployed site's value>'
export SRS_OWNER_PASSWORD='<the owner's password>'
bun src/cli.ts publish techstudy --owner paul --data documents
```

These are the steps of `publish`:

1. It checks the login of the Turso CLI.
2. It checks that no Turso database of that name has tables.
3. It builds `<database>.db` (or `--file`) from `.srs/migrations`.
4. It registers the owner with `OPAQUE_SERVER_SETUP`.
5. It loads the rows.
6. It checks the file with `integrity_check` and `foreign_key_check`.
7. It leaves the file in WAL mode with an empty log.
8. It uploads the file with `turso db import`.
9. It counts the rows in Turso.
10. It prints the URL and a new token.

These rules apply to the steps:

- If step 1 or 2 fails, `publish` stops before it builds anything. It can
  replace an empty database that a failed upload left.
- At step 4, `OPAQUE_SERVER_SETUP` must be the value that the site runs with.
  If not, the owner cannot log in there.
- At step 5, the rows come from one of two sources:
  - `--from <file.db>` copies an SQLite or Turso file whose tables match the
    schemas, as `import --data` does
    ([Existing databases](../architecture/existing-databases.md)).
  - `--data <folder>` posts every JSON:API document in the `.json` files of
    the folder, in file-name order, as the owner.
- Each document from `--data` goes through the API, so the schemas, relations
  and access rules check every row. If the API refuses a document, the build
  stops and names the file. Nothing stays behind.
- Step 7 is necessary because `turso db import` requires it.
- At step 9, if the counts do not match, `publish` removes the empty database
  that a failed upload leaves. It waits a minute and tries again, three times
  at most. It reports a database that holds some rows, and never removes it.
- Step 10 gives the values for `SRS_DATABASE_URL` and `SRS_DATABASE_TOKEN`.

`--no-upload` stops after step 7. `SRS_TURSO_CLI` names another command to run
in place of `turso`. The tests use a stand-in
(`spec/helpers/fake-turso.ts`). The Rust program does the same with
`srs publish`, and it registers the owner with its own OPAQUE client.
`SRS_PUBLISH_WAIT_SECONDS` sets its wait between upload attempts (default 60).

## Settings

All settings are environment variables. `.env.example` lists them with their
defaults.

| **Variable** | **Default** | **Meaning** |
| --- | --- | --- |
| `DB_PATH` | `.db` | Database file |
| `PORT` | `5734` | Listening port |
| `MIGRATE_ON_START` | `true` | `false` to apply migrations yourself |
| `OPAQUE_SERVER_SETUP` | none | Server key for built-in accounts; losing or changing it locks every built-in user out |
| `SRS_SERVER_KEYS` | none | Server key bundle for the Noise transport (`srs-keys-v1:` and 64 secret bytes). Changing it breaks every client pinned to its fingerprint |
| `SRS_PREVIOUS_SERVER_KEYS`, `SRS_KEY_TRANSITION` | none | Set together by the `rotate-keys` command during a key rotation; remove both after the stop date |
| `SRS_DATABASE_URL` | none | A remote Turso database (`libsql://…`); unset means the embedded file at `DB_PATH` |
| `SRS_DATABASE_TOKEN` | none | The remote database's access token |
| `SRS_TRANSPORT` | `noise` | `noise` serves everything through the encrypted channel and needs `SRS_SERVER_KEYS`; `bearer` serves routes directly and needs TLS |
| `SRS_RETAIN_READS` | `false` | `true` keeps the signature of every signed read in the audit log, not only reads a resource lists in `x-access.signed` |
| `SRS_ALLOW_RESET` | `true` | `false` turns off admin password resets; a forgotten password then means a new account |
| `SRS_ADMINS` | none | Usernames that always hold the `admin` role |
| `SRS_MAX_BODY_BYTES` | `1048576` | Largest accepted request body |
| `SRS_RATE_LIMIT_PER_MINUTE` | `600` | Requests per client address per minute; `0` turns it off |
| `SRS_TRUSTED_PROXY_HOPS` | `0` | Reverse proxies in front of the server |
| `SRS_CORS_ORIGINS` | none | Comma-separated browser origins allowed to call the API; `*` allows any |
| `SRS_LOG` | `true` | `false` turns off the JSON request log |
| `SRS_BACKUP_DIR` | none | Folder for scheduled backups; unset means no backups |
| `SRS_BACKUP_INTERVAL_HOURS` | `24` | Time between backups |
| `SRS_BACKUP_KEEP` | `7` | Newest backups to keep |
| `SRS_IMPL_SCHEMA` | `ts` | `rust` loads schema files, builds tables and views and plans migrations with the Rust schema engine through the native module, which must be built with `bun run build:native`; the server does not start without it |
| `SRS_IMPL_QUERY` | `ts` | `rust` parses list queries and writes the SQL that reads rows with the Rust query compiler; the SQL still runs in TypeScript. Needs the native module |
| `SRS_IMPL_ACCESS` | `ts` | `rust` writes the access conditions (owner, visibility, share, role and inheritance) and the role checks in Rust. Needs the native module |
| `SRS_IMPL_STORE` | `ts` | `rust` opens the embedded file (`DB_PATH`) and connects to a remote Turso database (`SRS_DATABASE_URL`) through Rust, so the server reaches the database only through the native module |
| `SRS_IMPL_PROTOCOL` | `ts` | `rust` runs the protocol (Noise handshake, envelopes, replay window, account messages and signatures) in Rust through the native module, which must be built with `bun run build:native`; the server does not start without it |

The server does not start without `OPAQUE_SERVER_SETUP`. In the `noise`
transport, it also does not start without `SRS_SERVER_KEYS`.

## Behind a reverse proxy

Terminate TLS at the proxy. Set `SRS_TRUSTED_PROXY_HOPS` to the number of
proxies in front of SRS (1 for a single proxy). SRS then takes the client
address from the matching entry of `X-Forwarded-For`, from the right. Thus a
client cannot choose its own address by sending the header.

With the default of `0`, SRS attributes every request to the socket peer.
Behind a proxy, the socket peer is the proxy itself. Then all users share one
rate-limit bucket and one login-throttle bucket.

The proxy must also set its own request timeouts. It must remove any
`X-Forwarded-For` that it did not add.

## Request limits and headers

- A body larger than `SRS_MAX_BODY_BYTES` gets `413` with a JSON:API error.
  The socket layer refuses it before it reads it.
- Every response has the standard security headers.
- Without `SRS_CORS_ORIGINS`, the server sends no CORS headers. Thus browsers
  allow only same-origin use.
- Sessions are bearer tokens in the `Authorization` header, not cookies. Thus
  cross-site request forgery does not apply, and CORS is the only browser
  gate.
- A request over the rate limit gets `429` with `Retry-After`. Each process
  holds the limit in memory. Login and registration have separate limits,
  which the database stores.

## Health and logs

- `GET /healthz` answers while the process is up.
- `GET /readyz` also runs a query. It answers `503` if the database does not
  respond.
- Each request writes one JSON line to standard output. The line has the
  time, the request id, the method, the path (no query string), the status,
  the duration in milliseconds, and the user id.
- The server uses the `X-Request-Id` request header when it is a short token.
  If not, the server generates an id. The response returns the id.
- On `SIGTERM` or `SIGINT`, the server stops accepting connections, finishes
  the requests in flight, and closes the database.

## Backups

Set `SRS_BACKUP_DIR`. SRS then writes a consistent copy of the live database
every `SRS_BACKUP_INTERVAL_HOURS` and keeps the newest `SRS_BACKUP_KEEP`
copies. It logs `{"event":"backup"}` or `{"event":"backup_failed"}`. At
startup, SRS makes a backup only when the newest one is older than the
interval.

For each backup, SRS does these steps:

1. It writes the backup under a temporary name.
2. It opens the backup.
3. It checks the backup with `PRAGMA integrity_check`.
4. It confirms that the backup holds the system tables.
5. It renames the backup into place.

Thus the folder never contains a half-written file. Copy the folder off the
machine. A backup beside the database does not survive the loss of the disk.

While the server is stopped, the `backup <file>` command writes one verified
copy by hand.

## Restore

```bash
# stop the server first
bun src/cli.ts restore /backups/srs-2026-11-24T07-41-06.218Z.db --force
# start the server
```

`restore` does these steps:

1. It verifies the backup.
2. It copies the backup beside the database.
3. It verifies the copy.
4. It swaps the copy in with one rename.

It refuses without `--force` when a database already exists. The server locks
the database while it runs. Thus a restore into a running server fails, and it
does not corrupt the database.

Test a restore before you need one. Restore the latest backup on a spare
machine and query it.

Back up `OPAQUE_SERVER_SETUP` separately, in a secret store. If you restore a
database without it, built-in users cannot log in.
