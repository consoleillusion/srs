---
style: ste
summary: >
  Authored views: read-only resources that a schema declares. Their rules for
  sources, paths and relations, how they inherit access from the base table,
  and their known limits.
links: []
---

# Authored views

Status: **Implemented** in `src/db/build/view.ts` and `src/db/views.ts`. The
Rust files are `crates/srs-schema/src/authored.rs` and
`crates/srs-schema/src/views.rs`. The tests are
`spec/unit/db/authored-views.test.ts` and `conformance/schema`.

## Decision

A schema declares an authored view, which is a read-only resource. The view
projects fields and direct relations from a base table without hand-written
SQL. `x-view: true` marks a view. SRS reads a top-level `x-source` only when
`x-view` is true.

## Rules

- Every view has an `x-source` that names its base table.
- Every property has an `x-source` path that starts with the base table name.
- A view must have `id`, `owner` and `visibility`. They come directly from the
  base row.
- A column path can follow `one` relations, such as `article.author.name`. It
  must not cross a `many` relation.
- A relation-valued property names a direct relation of the base table. Use
  `type: object` for `one` and `type: array` for `many`.
- A view must not declare `x-relations`. Nobody can share a view, a view does
  not inherit access, and nobody can write to a view through the API.
- A view reads only exposed tables, columns, relations and join tables.

## Access

A read of a view uses the `read`, `signed` and `roles` policy of the base
table. A view can be stricter. But a view cannot make a session-only table
public, and it cannot remove a signature or role requirement. A write returns
`405`.

## Known limits

- The generator rejects nested relation-valued properties.
- When a view projects a scalar column through a related row, the read policy
  of that related row does not filter the column.
- The database view builds every embedded relation, also when a request asks
  for a sparse fieldset.
