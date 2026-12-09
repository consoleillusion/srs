---
style: ste
summary: >
  The product goal of SRS, the goals that every design choice follows, the
  constraints that no change can break, and the non-goals.
links: [implementation, threat-model, requests, operations]
---

# Goals

Status: **Implemented**, with the single Rust binary. Pluggable databases are
**Specified** ([Implementation plan](../engineering/implementation.md)).

## Product goal

Turn a folder of JSON Schema files into a secured backend that anyone can run
with one command. The backend runs on the internet, or on an internal network
without TLS.

## Goals

- **Schema is the source of truth.** SRS derives tables, relations, views,
  migrations and API resources from schema files.
- **Secure by default.** A new resource is private. Only a caller with a
  session can read it, and nobody can share it until the schema opens it.
- **Secure without TLS.** With the Noise transport, SRS encrypts and signs
  every request and authenticates both ends. Thus SRS is safe on networks
  where TLS is impractical ([Threat model](../security/threat-model.md)).
- **Accountable writes.** You can trace a signed request to a key that only
  the user's password unlocks. The server cannot forge that key's signature
  ([Signed requests](../security/requests.md)).
- **Simple to run.** One process, one database file, settings in environment
  variables, and no external services. The end state is a single static
  binary that can also use PostgreSQL or MySQL
  ([Implementation plan](../engineering/implementation.md)).
- **Deterministic generation.** The same schemas produce the same database
  objects and SQL in the same order.
- **One runtime contract.** Migration generation and the running server use
  the same built schema. Thus the database and the API cannot drift.
- **Hide by construction.** Hidden tables, columns and relations are absent
  from the registry, the catalog, queries and responses. SRS does not filter
  them out afterwards.
- **Standard parts.** The cryptography comes from published, vetted protocols
  and libraries: Noise, OPAQUE, Ed25519 and ChaCha20-Poly1305. SRS writes only
  the joins between them, and this book specifies those joins.
- **Behaviour is tested.** Tests cover generation, migrations, the API,
  authorization, authentication, the transport and the client.
  Language-neutral conformance suites define the correct behaviour of every
  replaceable piece, so you can check any implementation against them.

## Constraints

- SRS executes no raw user SQL.
- Passwords never leave the client.
- Nobody edits a generated migration by hand. An applied migration does not
  change.
- The API is JSON:API 1.0.
- `owner` always references `user.id`, never a group.
- Do not make security weaker to adopt a standard or a library. A standard
  option that is weaker than the default stays opt-in, and the book records
  that it is weaker.

## Non-goals

- A general-purpose ORM, SQL console or query builder.
- A policy language beyond the `x-access` model.
- Horizontal scaling on SQLite: one process serves one database
  ([Operations](../operations/operations.md)).
- Protection for a client whose code comes over an untrusted network
  ([Threat model](../security/threat-model.md)).
- Treating the existence of a hidden row as public information.
