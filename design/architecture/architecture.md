---
style: ste
summary: >
  Both read the same `.srs` folder, settings and database, so a project can be served by either and moved between them. Only the TypeScript implementation has a serverless handler, since serverless platforms run JavaScript functions.
links: [implementation, migrations, transport, requests, http-api, access-control]
---

# Architecture

Status: **Implemented** twice, and the two are interchangeable. In
TypeScript on Bun: `src/cli.ts`, `src/server/start.ts` and
`src/server/app/index.ts`, checked end to end by `conformance/http` and
`spec/unit/server/app.test.ts`. In Rust, as one program: the crates under
`crates/`, with `crates/srs-server/src/main.rs` and
`crates/srs-server/src/app.rs`, checked by `conformance/http` run against the
program and by `spec/rust-server.test.ts` ([Implementation plan](../engineering/implementation.md)).

Both read the same `.srs` folder, settings and database, so a project can be
served by either and moved between them. Only the TypeScript implementation
has a serverless handler, since serverless platforms run JavaScript functions.

## Generation

```text
schema files ─► loadSchemas ─► deriveSchemas ─► buildSchema ─┬─► views
                                                              ├─► migrations
                                                              └─► API registry
```

- `loadSchemas` reads `.json`, `.yaml` and `.yml` files, resolves `$ref`, and
  always adds the system schemas.
- `deriveSchemas` turns relation declarations into foreign-key columns, join
  tables and inferred inverse relations.
- `buildSchema` produces the ordered table definitions, views, triggers and
  indexes.
- `planMigration` compares the built schema with the recorded database state
  ([Migrations](migrations.md)).

## Runtime

A request passes through these layers in order:

1. **Transport.** Request limits and security headers, then either the Noise
  channel, which decrypts and checks the request signature ([Transport](../security/transport.md),
  [Signed requests](../security/requests.md)), or a bearer session check in the bearer transport ([HTTP API](http-api.md)).
1. **Guard.** Resolves the resource, the operation and the caller's roles, and
  refuses writes to read-only views.
1. **Handlers.** Generic JSON:API handlers read from generated views and write to
  base tables, applying access rules centrally ([Access control](access-control.md)).
1. **Audit.** Audited writes add an `audit_log` row in the same transaction,
  together with the retained request signature.

The Noise layer turns an encrypted envelope into an ordinary request and hands
it to the same application, so resource routes do not depend on the transport.

## Storage

One SQLite-compatible database file (Turso), opened by one process, or a
remote Turso database. Both implementations use the same Turso engine at the
same version. PostgreSQL and MySQL are planned (v1.1, [Implementation plan](../engineering/implementation.md)). Users,
OPAQUE records, identity public keys, login records, session certificates,
retained signatures and the audit log are stored there. Channel keys and replay
windows are held in memory only.

## Module boundaries

Generation, storage, HTTP, transport and accounts are separate modules. The
transport knows nothing about resources; resource handlers know nothing about
encryption; the account layer is the only code that touches OPAQUE and identity
keys.

These boundaries are also the units of replacement: the Rust implementation
replaced the TypeScript one module at a time, in the order and with the checks
given in [Implementation plan](../engineering/implementation.md), and the crates follow the
same boundaries: `srs-schema` (generation), `srs-store` (storage),
`srs-protocol` (transport and account messages), `srs-query` (queries and
access) and `srs-server` (HTTP, accounts and commands).
