---
style: ste
summary: >
  Why SRS exists: the backend that almost every application needs, which
  people write again by hand each time. What SRS does, its benefits, the uses
  it suits and the uses it does not suit.
links: [transport, accounts, requests, implementation, existing-databases, operations, threat-model]
---

# Why SRS

Status: **Implemented**, except where a use names a planned feature.

## The problem

Almost every application needs the same backend: tables, an API over them,
accounts, and rules for who can read and change which rows. Each time,
someone writes this backend again by hand. That work is slow and repetitive.
It is also where most security mistakes occur:

- a forgotten ownership check;
- a list endpoint that leaks private rows;
- passwords that the server stores badly;
- an API that is only safe behind a TLS setup that nobody maintains.

Existing databases have the same gap from the other side. The data is there.
But to give another program, a team or the public safe access to it, you must
first build and secure an API around it.

## What SRS does

SRS turns JSON Schema files into a complete, secured backend. From the schemas
alone, SRS does these things:

- It creates the database tables, relations and views.
- It migrates the database when the schemas change.
- It serves a standard JSON:API over the database, with user accounts,
  per-row access control, sharing, roles and an audit log.

You write nothing for each resource.

SRS runs as one process with an embedded SQLite database, so it needs no other
service. It is secure without TLS. Every request is encrypted to a server key
that the client has pinned. After login, a key signs every request, and only
the user's password unlocks that key.

## Benefits

- **No backend code.** Add a schema file, and you get a table, migrations and
  a full JSON:API resource. The resource can list, filter, sort, paginate,
  include related rows, create, update, delete and manage relationships.
- **Secure by default.** A new row is private to its owner. A row that a
  caller cannot read looks like a row that does not exist. One line of schema
  opens a resource to the public, to signed-in users, to named users and
  groups, or to a role.
- **Secure without TLS.** The Noise transport encrypts and authenticates every
  request. Thus SRS is safe on internal networks, home labs and devices where
  certificates are impractical ([Transport](../security/transport.md)).
- **Passwords never leave the client.** With OPAQUE, the server never sees a
  password. A thief who steals the database cannot use it to guess passwords
  offline ([Accounts and login](../security/accounts.md)).
- **Accountable changes.** The user's key signs every write, and the server
  keeps the signature. Thus the database alone can prove later who changed
  what, even to someone who does not trust the server
  ([Signed requests](../security/requests.md)).
- **Standard API.** The API is JSON:API 1.0, so existing clients and tools
  work, and every resource behaves the same way.
- **One source of truth.** The schemas generate the database, the API, the
  migrations, the TypeScript types and the catalog. Thus none of them drift.
- **Simple to run.** You run one process with one database file, and you set
  the settings in environment variables. You need no database server,
  identity provider or certificate authority.
- **Grows with the project.** A hosted or server database can replace the
  embedded file: you set a URL and a token
  ([Implementation plan](../engineering/implementation.md)). The server will
  become a single binary.

## Uses

- **Scaffolding a new application.** Write the schemas, then run `init` and
  `serve`. The backend is then complete: a modern, standardised, secure
  JSON:API with accounts, ready for a web or mobile front end. The same server
  carries the project from prototype to production without a rewrite.
- **An API over an existing database.** Import the tables of a database as
  schemas ([Existing databases](../architecture/existing-databases.md)), with
  their keys. SRS adds its own columns, tables and views. It serves the data
  as private, shared or public data, with access control from the first
  request. Today the source can be SQLite.
- **Internal tools and home labs.** Inventory, booking, asset and runbook
  tools on a local network, without a TLS setup.
- **Devices and sensors.** Give each device its own account. Readings arrive
  encrypted and signed, and you can trace each reading to the device that sent
  it.
- **Records that must be accountable.** Approvals, inspections, timesheets,
  maintenance logs and invoices. The person who makes each entry signs it, and
  you can check the signature later from the database alone.
- **Sharing data between teams or organisations.** Owners share individual
  rows with users or groups, as read-only or editable rows. SRS audits every
  change.
- **Publishing a dataset.** Anyone can read the data. Only holders of an
  editor role can change it (the `public-catalog` template).
- **AI agents.** The catalog describes every resource well enough for a model
  to write valid requests. Each agent gets its own account, and the agent signs
  every action, so you can attribute each action to it. Models can also write
  schemas, and the meta-schema tells them exactly what is wrong.
- **A backend inside a Bun application.** `createApp` mounts the same API in
  an existing program.
- **Learning.** A working, tested example of OPAQUE, Noise, request signing
  and row-level access control.

## What SRS is not for

- **Custom business logic in the server.** SRS has no hooks for code that runs
  on a write. Logic lives in clients or in other services.
- **Analytics.** Queries are the JSON:API filters, not arbitrary SQL.
- **Many server processes on one SQLite database.** One process serves one
  database file ([Operations](../operations/operations.md)).
- **Live updates.** SRS has no subscriptions or push. Clients poll.
- **Web pages delivered over an untrusted network.** A browser client must
  load its code from a trusted origin
  ([Threat model](../security/threat-model.md)).
