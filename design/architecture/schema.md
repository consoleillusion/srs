---
style: ste
summary: >
  Why JSON Schema is the only source of truth for the database and the API,
  the rules that turn schema files into tables, columns and relations, the
  generated TypeScript types, and the consequences.
links: [schema-keywords, requests]
---

# Schema

Status: **Implemented**.

## Decision

JSON Schema is the only source of truth for the database and the API. Schema
files declare columns, relations, access rules and read-only views. The
generator derives everything else.

## Rules

- A schema `title` becomes a snake_case table name and resource type.
- Table, column and relation names are snake_case.
- Every table has `id` (a UUIDv7, stored as a 16-byte blob), `updated_at` and
  `owner`. An exposed table also has `visibility`.
- A property with `x-primary` replaces `id` as the key. Thus an existing table
  keeps its own ids ([Schema reference](../requirements/schema-keywords.md),
  *Keys*).
- A `one` relation adds a foreign-key column when the schema does not declare
  one.
- A `many` relation uses a join table, unless an inverse `one` relation
  exists.
- `x-exposed: false` removes a table, column or relation from every API
  surface at build time.
- `x-append-only: true` generates triggers that reject every `UPDATE` and
  `DELETE` on the table.
- The generator checks every schema file against a meta-schema of the
  supported keywords (`src/db/meta-schema.ts`). The check occurs after `$ref`
  resolution and before the generator makes SQL.
- An unknown `x-` keyword, a misspelt standard keyword or a bad value causes a
  failure. The failure gives the file and the JSON pointer of each problem, and
  it reports all the problems at once.
- The generator validates relation and access declarations before it makes
  SQL.
- SRS always loads the system schemas: `user`, `user_group`, `key`,
  `user_role`, `audit_log`, `request_nonce`, `auth_limit` and `schema`.
  Account and transport state lives in hidden system tables, never in exposed
  tables.
- SRS keeps the key history. You cannot delete a user that owns keys
  (`onDelete: restrict`), so every retained signature stays attributable
  ([Signed requests](../security/requests.md)).

## Generated types

The `init` command writes `.srs/types.ts`. For each exposed resource, the file
has these types:

- its attributes, with read-only columns marked `readonly` and optional
  columns as `T | null`;
- its relationships;
- a resource-object type.

The file also has the document types `Collection<T>` and `Single<T>`. The
client uses them as type arguments:
`client.get<Collection<'article'>>('/article')`.

## Consequences

The build is deterministic, and migration generation is idempotent. The same
built schema drives the migration writer and the running application.
[Schema reference](../requirements/schema-keywords.md) gives all the keywords.
