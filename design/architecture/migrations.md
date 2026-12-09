---
style: ste
summary: >
  How SRS generates migrations: it compares the built schema with the recorded
  database state. The rules for new, changed and removed objects, and why
  migrations are deterministic and never change after SRS applies them.
links: []
---

# Migrations

Status: **Implemented** in `src/db/generate-migration.ts`,
`src/db/migration-plan.ts` and `src/db/migrate.ts`. The Rust files are
`crates/srs-schema/src/migration.rs` and `crates/srs-server/src/commands.rs`.
The tests are `conformance/schema`, `spec/unit/db/migration-plan.test.ts`,
`spec/unit/db/migrate.test.ts` and `spec/unit/db/idempotency.test.ts`.

## Decision

SRS generates a migration: it compares the built schema with the recorded
database state. Migrations are deterministic. A migration does not change
after SRS applies it, and nobody edits a migration by hand.

## Rules

- A state file records the SQL of every table, trigger and view that the
  migrations create.
- The migration creates new objects.
- The migration rebuilds a changed table in four steps:
  1. Create the new table.
  2. Copy the columns that the table keeps.
  3. Drop the old table.
  4. Rename the new table.
- The migration drops views and triggers before a table rebuild. It creates
  them again at the end.
- The migration drops the objects that are no longer in the schema.
- An unchanged schema makes no migration.
- `__migrations` records each applied migration, and the record never changes.
- The `serve` command does not start when the schemas differ from the
  fingerprint that the `init` command recorded.
- CI generates the migrations twice. CI fails if the second run finds changes.

## Consequences

You can review each database change as SQL and repeat it from an empty
database. The tests apply every migration, so the tests run the generated SQL.
Nobody assumes that it works.
