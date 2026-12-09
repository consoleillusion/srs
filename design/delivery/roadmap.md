---
style: ste
summary: >
  The live list of all planned work: how to use the roadmap, the release
  series and their state, and each task with its version, its done-when
  condition and its state. Add work here before you start it.
links: [contributing, deployment, transport, accounts, requests, lifecycle, status, accounts#session-certificates, http-api, requests#retention, console, existing-databases, implementation, device, encryption, lifecycle#server-key-rotation]
---

# Roadmap

Status: **Implemented**. This chapter is the live list of work.

## How to use this roadmap

- Work is in release series. Each series is a minor version (`v0.3`). Each
  task in a series is a patch version (`v0.3.4`).
- Versions follow semantic versioning. `v1.0.0` is the Rust release, after it
  has run in production for thirty days.
- When a task is done, set the `version` in `package.json` to the version of
  the task. Tag the commit with it (`git tag v0.3.4`). The current version is
  the last task that is done.
- Release the series in order, and the tasks in a series in order.
- A task can start when the tasks that it depends on are done. The roadmap
  notes a dependency when it is not simply the task before.
- You can develop a later series beside an earlier one. But release it after
  the earlier one.
- Each task has a *done when* condition. A task is done only when these
  conditions are true:
  - the done-when condition is true;
  - the standard checks pass ([Working on SRS](../governance/contributing.md));
  - the state of the task in this chapter is **Done**;
  - the status lines of the chapters that the task touched are updated.
- The states are **Done**, **Next** (can start now), **Later** (blocked by
  earlier tasks) and **Open** (needs a design decision first; do not build).
- Add new work here before it starts, as a task with a version and a
  done-when condition. When you insert a task, renumber only the unreleased
  tasks after it.

| **Series** | **Goal** | **State** |
| --- | --- | --- |
| v0.1 | Core: schema to tables, views, migrations, JSON:API, OPAQUE accounts, access control | Done |
| v0.2 | Production hardening of the current server | Done |
| v0.3 | Secure transport and accountable accounts, in TypeScript | Done |
| v0.4 | Schema authoring workflow and existing databases | Done |
| v0.5 | Conformance suites | Done |
| v0.6 | Wire-format freeze and real use | Done |
| v0.7 | TypeScript release readiness | Done |
| v0.8 | Rust, piece by piece | Next |
| v0.9 | Thirty days of Rust in production | Later |
| v1.0 | Stable release: the tested Rust version | Later |
| v1.1 | Pluggable databases | Later |
| v1.2 | JSON:API 1.1 and Dhall schemas | Later |
| v1.3 | Encrypted fields | Later |
| v2.0 | Post-quantum cryptography | Later |

## v0.1 — Core

Done (`v0.1.0`). The series built these parts:

- schema loading and derivation, relations and join tables;
- generated and authored views, and deterministic migrations;
- the JSON:API with filtering, sorting, pagination, sparse fieldsets and
  includes;
- OPAQUE registration and login;
- owner-based access control with visibility, sharing, roles, inheritance and
  audit;
- per-resource signed requests in the bearer transport;
- the TypeScript client.

## v0.2 — Production hardening

`v0.2.0` built these parts:

- the request body limit, CORS, security headers and the request rate limit;
- the proxy-aware client address, and request logging with ids;
- the health and readiness routes, and graceful shutdown;
- scheduled verified backups, the `backup` command and the `restore` command;
- CI, the container image and the deployment reference.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.2.1 | Make `key.user` `onDelete: restrict` | The system schema says `restrict`; a migration is generated; a test shows deleting a user who owns keys fails with `409`. | Done |
| v0.2.2 | Verify CI on GitHub | The workflow passes on a push to the repository. | Done |
| v0.2.3 | Verify the container image | `podman build` succeeds; a container with a mounted project serves `/readyz` as `200`, takes a backup, and stops cleanly on `SIGTERM`. Steps recorded in [Deployment](../operations/deployment.md). Checked with Docker and with rootless Podman. | Done |
| v0.2.4 | Built-in accounts only | Sign-in is OPAQUE only; no external identity provider is needed or accepted (D053). | Done |
| v0.2.5 | Metrics | With `SRS_METRICS_PORT` set, a second listener on `127.0.0.1` serves Prometheus text format: requests by route pattern and status, request duration histogram, login successes and failures, backup age. Off by default. Tests cover the output. | Done |
| v0.2.6 | Protect `audit_log` in the database | Triggers make `UPDATE` and `DELETE` on `audit_log` fail; a test proves it. | Done |
| v0.2.7 | Ed25519 from `@noble/curves` | `tweetnacl` is removed; signing and verification use `@noble/curves`; existing signing tests pass unchanged. | Done |
| v0.2.8 | One-way documentation | The reference lives in the book (the requirements part); client usage is TSDoc; `doc/` holds only TypeDoc output and is not committed; no hand-written Markdown reference remains. | Done |

## v0.3 — Secure transport and accounts (TypeScript)

Specified in [Transport](../security/transport.md), [Accounts and login](../security/accounts.md), [Signed requests](../security/requests.md) and [Account lifecycle](../security/lifecycle.md). Every task adds
its attack tests from the list in [Status and verification](status.md) as it goes.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.3.0 | Encoding helpers | Length-prefixed field encoding and the fixed certificate layout ([Session certificates](../security/accounts.md#session-certificates)), with fixtures in `conformance/protocol/encoding/`. Depends on v0.5.0, which defines the fixture format. | Done |
| v0.3.1 | Server key bundle | the `init` command creates the bundle when `SRS_SERVER_KEYS` is unset and prints the `srs1:` fingerprint; `GET /noise/keys` serves the bundle; fingerprint fixtures exist. | Done |
| v0.3.2 | Noise NK handshake | `POST /noise/handshake` works; the implementation passes the published `Noise_NK_25519_ChaChaPoly_BLAKE2s` test vectors; handshake rate limit in place. | Done |
| v0.3.3 | Envelope and replay window | `POST /noise` decrypts into an ordinary request and encrypts the response; replay, reorder, truncation and cross-channel tests pass. | Done |
| v0.3.4 | Strict mode | `SRS_TRANSPORT=noise` serves only the clear routes in [HTTP API](../architecture/http-api.md); a downgrade test passes. | Done |
| v0.3.5 | Identity keys and registration | Registration creates the wrapped identity key with proof of possession; a test shows a key without proof is refused. | Done |
| v0.3.6 | Bound login and certificates | Login checks the binder, creates login records and accepts certificates per [Session certificates](../security/accounts.md#session-certificates); relayed-login and swapped-key tests pass. | Done |
| v0.3.7 | Resume | A client resumes after a server restart without the password; a certificate for an ended login is refused. | Done |
| v0.3.8 | Signing and retention | Every request after login is verified; audit rows retain signatures and bodies per [Retention](../security/requests.md#retention); an offline verifier script checks a retained signature from the database alone. | Done |
| v0.3.9 | Client transport | `createSecureClient({ baseUrl, serverKey })` speaks the Noise transport end to end against a real the `serve` command process over HTTP. | Done |
| v0.3.10 | Logout, devices, password change | The routes in [Account lifecycle](../security/lifecycle.md) work, with tests. | Done |
| v0.3.11 | Revocation, admin reset, disabling users | As specified in [Account lifecycle](../security/lifecycle.md), including `SRS_ALLOW_RESET`, with tests. | Done |
| v0.3.12 | Server key rotation | the `rotate-keys` command and transition statements work; a forged statement is refused. | Done |
| v0.3.13 | Browser check | The secure client works in a real browser on a plain-HTTP page loaded from a trusted origin, with no `crypto.subtle`: `spec/browser.test.ts` drives the console in headless Chrome on a LAN address ([Console](../requirements/console.md)). | Done |
| v0.3.14 | Browser console | The `console` command serves a page that connects to a pinned server, registers, logs in, and lists, creates, updates and deletes resources over the Noise transport ([Console](../requirements/console.md)). | Done |
| v0.3.15 | Try it | `bun run try` starts a throwaway server and the console, configured for each other, and prints a link with the server URL and fingerprint filled in; the browser test runs it. | Done |

## v0.4 — Schema authoring workflow

This series makes it reliable for people and AI models to add a resource. It
does not depend on v0.3.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.4.0 | Schema validation | Schema files are validated against a meta-schema of the supported keywords before any SQL is generated; every error names the file and the JSON pointer of the fault. | Done |
| v0.4.1 | Type generation | the `init` command writes TypeScript types for every exposed resource, used by the client. | Done |
| v0.4.2 | Schema catalog | The resource catalog at `GET /` describes each resource's attributes and relations. | Done |
| v0.4.3 | Templates | Example schemas for common patterns (owned notes, shared documents, public catalog, chat with inherited messages) with tests that load them. | Done |
| v0.4.4 | Schema change guidance | The schema reference explains which changes rebuild tables and which lose data. | Done |
| v0.4.5 | Declared keys | A property marked `x-primary` replaces the generated `id`: integer keys are assigned by the database, text keys are chosen by the client, and relations, shares, filters and the audit log use the key (`spec/declared-keys.test.ts`). | Done |
| v0.4.6 | Import schemas from SQLite | `bun src/cli.ts import <file.db> --out schemas` writes one schema per table following the mapping in [Existing databases](../architecture/existing-databases.md), keeping keys with `x-primary`, and `import-report.md` listing what it could not carry over; the written schemas pass the meta-schema and `init`, and building them again changes nothing (`spec/import.test.ts`). | Done |
| v0.4.7 | Import rows | `import --data` copies every row into the SRS database in one transaction, keeping keys and foreign keys as they are; every row is owned by `--owner`. The source is opened read-only. | Done |

## v0.5 — Conformance suites

[Implementation plan](../engineering/implementation.md) defines the suites.
The protocol fixtures are written during v0.3.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.5.0 | Suite format and runner | The book defines the case format ([Implementation plan](../engineering/implementation.md)); a TypeScript runner runs every suite with the tests. | Done |
| v0.5.1 | Protocol suite | Complete for every message in the security part, including invalid inputs. | Done |
| v0.5.2 | Schema engine suite | `conformance/schema/`: built objects for each schema feature, build errors by code, and migration plans for adding and removing columns and tables. | Done |
| v0.5.3 | Query compiler and access suites | `conformance/query/`: the SQL and parameters of list reads for owners, anonymous callers, filters, related filters, shares and roles; `conformance/access/`: allow and deny for owners, other users, shares, groups, roles and declared keys. | Done |
| v0.5.4 | HTTP suite | `conformance/http/`: sessions against a server started as a process, through the Noise channel: transport, CRUD, validation, isolation, sharing, roles, relationships, pagination, declared keys and the catalog. | Done |
| v0.5.5 | Port the remaining end-to-end tests | Every resource-API behaviour the `spec/` end-to-end tests check is also an HTTP case (`conformance/http/sample-*.json`, on the sample schemas): creates, ownership, isolation, links across users, system resources, methods and media types, relationship routes, filters, includes, inherited access, roles, group sharing, visibility, signing and audit. Account and transport behaviour is pinned by the protocol suite, including bearer signing. | Done |

## v0.6 — Freeze

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.6.0 | Freeze the wire format | Every protocol string carries `v1` (`srs-noise-v1`, `SRS1`, `srs-keys-v1`, `srs-register-v1`, `srs-bind-v1`, `srs-identity-wrap-v1`, `srs-cert-v1`, `srs-req-v1`, `srs-rotate-v1`, `srs-signature-v1`); the protocol fixtures cover each; the freeze is D056. | Done |
| v0.6.1 | Real use | The practice quiz site runs on SRS without a protocol change; what it finds is fixed. Needs v0.6.2 to v0.6.5. techstudy.app runs on SRS from v0.6.9. | Done |
| v0.6.2 | Remote Turso database | `SRS_DATABASE_URL` and `SRS_DATABASE_TOKEN` select a remote Turso database for `serve`, `migrate`, `import` and the serverless handler; writes and transactions turn foreign keys on (`spec/serverless.test.ts`, with the driver replaced by a recording stand-in). Differences found on Turso Cloud (techstudy.app) fixed in v0.6.9. | Done |
| v0.6.3 | Serverless handler | `srs/serverless` builds a `Request` to `Response` handler on the bearer transport from `.srs/schemas.json`, under a base path; `migrate` applies migrations before a deploy. | Done |
| v0.6.4 | Indexed reads | Rows are read from base tables, never through views, so finding a row by id, a share, an inherited parent or a related row uses an index; `page[total]=false` skips the count. `spec/query-plans.test.ts` fails on any full table scan in those paths. | Done |
| v0.6.5 | Required to-many relations | `required: true` on a `many` relation keeps at least one member. | Done |
| v0.6.6 | Mount path | Links and bearer signatures include the path the API is mounted under; the package exports `createServerApp`, `openDatabase` and `applyMigrations`. | Done |
| v0.6.7 | Properties without a type | A property declared only by `oneOf`, `anyOf` or `$ref` is stored as JSON; ids and session keys use no Bun-only APIs, so the serverless handler runs on Node. | Done |
| v0.6.8 | Bundlers | Module paths come from `import.meta.url`, so SRS loads under Vite and Node bundles, such as an Astro site that mounts it. | Done |
| v0.6.9 | Turso Cloud | Every uuid is made in code, since Turso Cloud's `uuid7()` returns text; statements and transactions retry when the remote connection drops before `COMMIT`. | Done |
| v0.6.10 | Markdown design book | Every chapter is a `design/*.md` file, `design/index.typ` is the only Typst source and renders them with cmarker, `bun run design` writes `dist/srs.pdf`, and the book's contributor rules and references name Markdown. | Done |

## v0.7 — TypeScript release readiness

This series makes the TypeScript server ready. The Rust server is checked
against it. A step is done only when its check passes as written.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.7.0 | Suites on Turso Cloud | `bun run test:remote`, with `SRS_TEST_DATABASE_URL` and `SRS_TEST_DATABASE_TOKEN` naming a scratch Turso database, runs the protocol, schema, query, access and HTTP suites against it and passes. The script empties the scratch database first and refuses a database that holds rows it did not create. | Done |
| v0.7.1 | Publish command | `srs publish <database>` builds the site's database in a local file, loads it from a source (`--from` an SQLite file, or `--data` a directory of JSON:API documents), checks it, and uploads it with `turso db import` under a new name, never replacing a database that holds rows. It prints the URL and a new token. | Done |
| v0.7.2 | Import reads Turso files | `srs import --data` reads SQLite files written by the Turso engine, including its custom column types, as well as plain SQLite. | Done |
| v0.7.3 | Book matches code | Every **Implemented** claim in the book names a file or test that exists and passes; every **Specified** claim is marked as such; every command and path in the book is checked by the docs check (D065, `scripts/check-book.ts`). | Done |

## v0.8 — Rust, piece by piece

[Implementation plan](../engineering/implementation.md) gives the order and
the switching rules. Every Rust piece is checked against the TypeScript
server of v0.7.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.8.0 | Native-module proof of concept | A `napi-rs` module (`crates/srs-native`) loads in Bun on Linux, macOS and Windows and is built in CI. If Bun's Node-API support is insufficient, this is recorded and the plan is revisited before v0.8.1. | Next |
| v0.8.1 | `srs-protocol` | Passes the protocol suite natively and as WebAssembly; `SRS_IMPL_PROTOCOL=rust` passes all tests. | Done |
| v0.8.2 | `srs-schema` | Passes the schema engine suite; `SRS_IMPL_SCHEMA=rust`. | Done |
| v0.8.3 | `srs-query` | Passes the query suite; `SRS_IMPL_QUERY=rust`. | Done |
| v0.8.4 | Access decisions | Passes the access suite; `SRS_IMPL_ACCESS=rust`. | Done |
| v0.8.5 | `srs-store` | Rust owns the database, the embedded file and a remote Turso database chosen by `SRS_DATABASE_URL` and `SRS_DATABASE_TOKEN` as the TypeScript server does (v0.6.2); all suites pass on both. | Done |
| v0.8.6 | `srs-server` | The Rust binary passes the HTTP suite with no Bun process; released as a static binary. | Done |
| v0.8.7 | SRS on a device | `crates/srs-server` is a library with `device::Device` as [SRS on a device](../requirements/device.md) specifies: it opens a data folder with the app's schema files, migrates it, creates the owner, and answers requests in process; its tests list, create, read, update and delete rows, reopen the folder, and migrate it to changed schemas. | Done |
| v0.8.8 | Tauri sample app | `apps/sample` embeds a device store and lists, creates, edits and deletes rows of every resource, checked in headless Chrome; CI builds it as an Android APK. | Done |
| v0.8.9 | Design book in parts | Each chapter is in `design/<part>/<chapter>.md` with frontmatter, `design/index.md` gives the reading order, `scripts/check-design.ts` passes ([Developer documentation](../governance/documentation.md)), and `scripts/compile-pdf.sh` builds the light and dark PDFs. | Done |
| v0.8.10 | Benchmark part | `bun run bench:book` writes `design/benchmark/results.md` and its charts from `bench-results.md`, as Part X of the book, marked as generated and not a source of truth. | Done |
| v0.8.11 | Client protocol through WebAssembly | `createSecureClient` runs the protocol through the WebAssembly build of `srs-protocol` by default, with the build committed in `src/client/wasm/`; a test fails when that build is older than the Rust source; both client protocols give the same bytes; every client test, also in headless Chrome on plain HTTP, passes on it. | Done |

## v0.9 — Thirty days of Rust in production

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v0.9.0 | Rust in production | techstudy.app is served by the Rust binary of v0.8.6, with no TypeScript server, in production. | Next |
| v0.9.1 | Thirty days | techstudy.app runs one Rust version in production for 30 consecutive days. That version is the one tagged `v1.0.0`, so any change to it starts the count again. | Later |

## v1.0 — Stable release

`v1.0.0` is the Rust version that ran techstudy.app in production for thirty
days (v0.9.1). The maintainer tags it on that version, with no code changes
between the two. Projects install SRS from GitHub by its version tag.

From v1.0.0 on, these rules apply:

- The wire format is frozen
  ([Implementation plan](../engineering/implementation.md), D056). A breaking
  change to the HTTP API, the protocol or the schema keywords needs v2.0.0.
- A minor version (v1.1.0) adds features and breaks nothing. A patch version
  (v1.0.1) only fixes bugs.
- Every release has a `CHANGELOG.md` entry. It passes every suite on the
  embedded database and on Turso Cloud (v0.7.0).

## v1.1 — Pluggable databases

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v1.1.0 | Choose the SQL layer | A decision row selects `sqlx`, `sea-query` or both. | Later |
| v1.1.1 | PostgreSQL | Every suite passes against PostgreSQL. | Later |
| v1.1.2 | MySQL | Every suite passes against MySQL. | Later |
| v1.1.3 | Several processes | Open: shared replay windows, channel state and rate limits are designed before this is built. | Open |
| v1.1.4 | Import from other databases | the `import` command reads PostgreSQL and MySQL sources, by URL. | Later |

## v1.2 — JSON:API 1.1 and Dhall schemas

This series only adds things, so clients of the 1.0 API keep working. It
starts after v1.0.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v1.2.0 | JSON:API 1.1 | The server reports `jsonapi.version` `1.1`; accepts the `ext` and `profile` media type parameters and answers 415 or 406 for extensions it does not support, as 1.1 requires; accepts `lid` in create documents so a request can refer to a resource it creates; the HTTP suite covers each. | Later |
| v1.2.1 | Atomic operations | The atomic operations extension (`https://jsonapi.org/ext/atomic`): several creates, updates and deletes in one request, applied in one transaction, each checked against access rules and audited, with `lid` references between them. | Later |
| v1.2.2 | Dhall schema files | `.dhall` files are read beside `.json` and `.yaml`, evaluated to JSON Schema and checked by the meta-schema; a typed Dhall package for SRS keywords (`x-access`, `x-relations`, …) lets mistakes fail before `init`. The schema fingerprint covers the evaluated schema, so formatting changes do not force a migration. | Later |

## v1.3 — Encrypted fields

[Encrypted fields](../security/encryption.md) gives the design. The series
starts after v1.0, in Rust. The client side is TypeScript.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v1.3.0 | Encryption keys | Every account has an X25519 encryption key pair, its private half wrapped under the export key; password change rewraps it. Protocol fixtures cover the wrap and the seal. | Later |
| v1.3.1 | Owner-only encrypted fields | `x-encrypted: true` properties are encrypted by the client under a per-row key sealed to the owner; the server stores and returns only the envelope, refuses filters and sorts on it, and the meta-schema refuses keywords it cannot check. | Later |
| v1.3.2 | Shared encrypted rows | Sharing a row with a user seals its row key to them; removing the share deletes their copy, and the owner's client can re-key the row. | Later |
| v1.3.3 | Groups and recovery codes | Open: sealing to members who join a group later, and whether recovery codes are offered by default. | Open |

## v2.0 — Post-quantum cryptography

This series is a new wire format, so it is a major version: `srs-noise-v2`,
`srs-cert-v2` and `srs-req-v2`. Every change is hybrid: it combines a
classical and a post-quantum algorithm. Thus the result is not weaker than
today if one of the two is broken. The series starts after v1.0, in the Rust
protocol crate. The TypeScript client follows through WebAssembly.

| **Version** | **Task** | **Done when** | **State** |
| --- | --- | --- | --- |
| v2.0.0 | Hybrid transport | The handshake adds an ML-KEM-768 exchange to X25519 (a hybrid NK pattern, following PQNoise and the Noise hybrid forward-secrecy patterns), with the server's ML-KEM key in its key bundle and fingerprint. Recorded traffic stays confidential against a future quantum computer. Conformance cases cover it. | Later |
| v2.0.1 | Hybrid signatures | Identity, session and server keys become Ed25519 plus ML-DSA-65 pairs; a signature verifies only if both parts do. The cost, measured and recorded: an ML-DSA-65 signature is 3,309 bytes on every signed request and on every retained write. | Later |
| v2.0.2 | Hybrid key rotation | A server moves from a classical to a hybrid key bundle through a signed transition ([Server key rotation](../security/lifecycle.md#server-key-rotation)), so pinned clients follow without repinning. | Later |
| v2.0.3 | Post-quantum passwords | Open: OPAQUE is classical. Its messages already travel inside the hybrid channel, so recorded logins stay confidential, but it is not secure against an active quantum attacker. Replace it once a post-quantum asymmetric PAKE is standardised (the CFRG draft CPaceOQUAKE+ is a candidate) and has a maintained implementation. | Open |
