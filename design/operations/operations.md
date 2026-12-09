---
style: ste
summary: >
  How to run SRS: one process for each database, setup, secrets, where the
  server sits on the network, limits, health checks, metrics, logs, shutdown
  and backups.
links: [implementation]
---

# Operations

Status: **Implemented** in `src/server/http.ts`, `src/server/metrics.ts`,
`src/auth/limits.ts` and `src/db/backup.ts`. The tests are
`spec/unit/server/http.test.ts`, `spec/unit/server/metrics.test.ts` and
`spec/unit/db/backup.test.ts`. The Rust files are
`crates/srs-server/src/http.rs`, `crates/srs-server/src/metrics.rs`,
`crates/srs-server/src/limits.rs` and `crates/srs-server/src/backup.rs`, and
`spec/rust-server.test.ts` checks them.

## One process per database

The process that opens the database file locks it, so a second process cannot
open it. SRS runs one process for each database, and it scales up, not out.
This rule applies to every database backend until a design for shared channel
and replay state exists
([Implementation plan](../engineering/implementation.md)). Replay windows,
channel keys and the general request rate limit live in the memory of that
process.

## Setup

The `init <schemas>` command does these things:

- It generates the migrations.
- It records the schema fingerprint.
- It creates the secrets that do not exist yet: the OPAQUE server setup
  (`OPAQUE_SERVER_SETUP`) and, for the Noise transport, the server key bundle
  (`SRS_SERVER_KEYS`).
- It prints the fingerprint of the server key, which you give to clients.

The `serve` command applies the migrations and starts the server.

## Secrets

The OPAQUE server setup and the server key bundle stay outside the database,
in environment variables or files. Back them up separately. If you restore a
database without the OPAQUE setup, nobody can log in. If a server starts with
a different key bundle, every pinned client rejects it.

## Network placement

- Under `noise`, SRS can face the network directly. A reverse proxy is
  optional, and it cannot read the traffic.
- Under `bearer`, SRS must be behind TLS, usually a reverse proxy.
- Behind a proxy, `SRS_TRUSTED_PROXY_HOPS` tells SRS how many proxies to
  trust. SRS reads the client address from `X-Forwarded-For`, from the right.
  Thus a client cannot choose its own address.

## Limits and observability

- `SRS_MAX_BODY_BYTES` limits request bodies, at the socket and in the
  application.
- A request rate limit for each client applies to every route except the
  health checks.
- `/healthz` reports that the process is up. `/readyz` also queries the
  database.
- With `SRS_METRICS_PORT`, a second listener on `127.0.0.1` serves `/metrics`
  in the Prometheus text format. The listener is bound to loopback, so the
  network can never reach it. A local agent or proxy scrapes it.
- The metrics are: requests by method, route pattern and status; request
  duration histograms; login successes and failures; and the age of the last
  backup.
- Each request writes one JSON log line without the query string or the body.
  Under `noise`, the log has the decrypted path.
- On `SIGTERM`, the server stops accepting connections, finishes the requests
  in flight and closes the database.

## Backups

On a timer, the server makes a consistent copy of the live database in
`SRS_BACKUP_DIR`:

1. The server writes the copy under a temporary name.
2. The server checks the copy with `PRAGMA integrity_check`.
3. The server checks the system tables in the copy.
4. The server renames the copy into place.

The `restore` command verifies a backup and swaps it in with one rename,
while the server is stopped. Backups contain wrapped identity keys and OPAQUE
records. Both are useless without the passwords and the OPAQUE setup. But
protect backups as you protect the database.
