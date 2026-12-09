---
style: ste
summary: >
  How SRS is built: the two interchangeable implementations, the generation
  pipeline from schema files, the layers that a request passes through, the
  storage, and the module boundaries that the crates follow.
links: [implementation, migrations, transport, requests, http-api, access-control]
---

# Architecture

Status: **Implemented** twice, and the two are interchangeable:

- In TypeScript on Bun: `src/cli.ts`, `src/server/start.ts` and
  `src/server/app/index.ts`. `conformance/http` and
  `spec/unit/server/app.test.ts` check them end to end.
- In Rust, as one program: the crates under `crates/`, with
  `crates/srs-server/src/main.rs` and `crates/srs-server/src/app.rs`.
  `conformance/http`, run against the program, and `spec/rust-server.test.ts`
  check them ([Implementation plan](../engineering/implementation.md)).

Both read the same `.srs` folder, settings and database. Thus either one can
serve a project, and you can move a project between them. Only the TypeScript
implementation has a serverless handler, because serverless platforms run
JavaScript functions.

## Generation

```text
schema files ─► loadSchemas ─► deriveSchemas ─► buildSchema ─┬─► views
                                                              ├─► migrations
                                                              └─► API registry
```

- `loadSchemas` reads `.json`, `.yaml` and `.yml` files and resolves `$ref`.
  It always adds the system schemas.
- `deriveSchemas` turns relation declarations into foreign-key columns, join
  tables and inferred inverse relations.
- `buildSchema` makes the ordered table definitions, views, triggers and
  indexes.
- `planMigration` compares the built schema with the recorded database state
  ([Migrations](migrations.md)).

## Runtime

A request passes through these layers in order:

- **Transport.** It applies the request limits and the security headers. Then
  the Noise channel decrypts the request and checks its signature
  ([Transport](../security/transport.md), [Signed requests](../security/requests.md)).
  In the bearer transport, a bearer session check occurs instead
  ([HTTP API](http-api.md)).
- **Guard.** It finds the resource, the operation and the caller's roles. It
  refuses writes to read-only views.
- **Handlers.** Generic JSON:API handlers read from generated views and write
  to base tables. They apply the access rules in one place
  ([Access control](access-control.md)).
- **Audit.** An audited write adds an `audit_log` row in the same
  transaction, with the retained request signature.

The Noise layer turns an encrypted envelope into an ordinary request. It gives
that request to the same application, so the resource routes do not depend on
the transport.

## Storage

The storage is one SQLite-compatible database file (Turso) that one process
opens, or a remote Turso database. Both implementations use the same Turso
engine at the same version. PostgreSQL and MySQL are planned for v1.1
([Implementation plan](../engineering/implementation.md)).

The database holds the users, OPAQUE records, identity public keys, login
records, session certificates, retained signatures and the audit log. Channel
keys and replay windows stay in memory only.

## Module boundaries

Generation, storage, HTTP, transport and accounts are separate modules:

- The transport knows nothing about resources.
- The resource handlers know nothing about encryption.
- The account layer is the only code that touches OPAQUE and identity keys.

These boundaries are also the units of replacement. The Rust implementation
replaced the TypeScript one module at a time, in the order and with the checks
in [Implementation plan](../engineering/implementation.md). The crates follow
the same boundaries:

- `srs-schema`: generation.
- `srs-store`: storage.
- `srs-protocol`: transport and account messages.
- `srs-query`: queries and access.
- `srs-server`: HTTP, accounts and commands.
