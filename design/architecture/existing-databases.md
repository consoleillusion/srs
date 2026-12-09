---
style: ste
summary: >
  How the `import` command gives an existing SQLite or Turso database an SRS
  API: the two steps, how keys stay the same, how source types map to schema
  keywords, how rows are copied, and the open questions.
links: [schema-keywords]
---

# Existing databases

Status: **Implemented** for SQLite files and for files that the Turso engine
writes. The test is `spec/import.test.ts`. The Rust file is
`crates/srs-server/src/import.rs`, and `spec/rust-server.test.ts` checks that
it writes the same files. PostgreSQL and MySQL sources come after pluggable
databases (v1.1.4). The questions under *Open* are not settled.

## Decision

The `import` command gives an existing SQLite database an SRS API in two
steps. The command opens the source file only as read-only.

The Turso engine reads the source. It reads plain SQLite files and the files
that it writes itself. Turso allows column types that plain SQLite cannot
read, such as `uuid`. You can also import those files.

The first step writes the schemas:

1. Run `import <file.db> --out schemas`.
2. Read `import-report.md`.
3. Review the schema files.
4. Add `x-access` rules to the schema files.

The command writes one schema file for each table, from its columns, primary
key, unique constraints and foreign keys. It writes `import-report.md` beside
the folder. The report lists everything that the command could not carry
over. The files are ordinary schemas, so you can change anything in them
before you continue.

The second step copies the rows:

1. Run `init`.
2. Register the user who will own the rows.
3. Stop the server.
4. Run `import <file.db> --data --owner <username>`.

The command copies every row into the SRS database in one transaction.

The keys stay the same. A single-column integer or text primary key becomes
the `x-primary` property of its table
([Schema reference](../requirements/schema-keywords.md), *Keys*). Thus:

- rows keep their ids;
- foreign keys keep their values;
- other programs can still find rows by the ids that they know.

The schema file holds the key, so `init` always makes the same tables when you
run it again.

The command copies the rows. SRS does not serve the source database in place,
because SRS needs its own columns on every table (`owner`, `visibility`,
`updated_at`) and its own tables. If SRS added them to a live database that
another program uses, that program could break.

## Running it

From the repository root, with the source at `shop.db`:

```bash
bun src/cli.ts import shop.db --out schemas   # writes schemas/ and import-report.md
# review schemas/*.yaml and add x-access rules
bun src/cli.ts init schemas
# put the printed secrets in .env, then:
bun src/cli.ts serve
# register the owner (for example with the console), stop the server, then:
bun src/cli.ts import shop.db --data --owner paul
bun src/cli.ts serve
```

## Mapping

| **Source** | **Schema** |
| --- | --- |
| Table | One schema. Names become snake_case (`Customers` → `customers`). A name SRS already uses (`user`, `key`, …) gets the suffix `_imported`. |
| Column | One property, snake_case. `owner`, `visibility`, `updated_at`, and `id` when it is not the key, get the suffix `_source`. |
| Declared type | By SQLite's type affinity rules: names with `INT` → `integer`; `CHAR`, `CLOB`, `TEXT` → `string` (`maxLength` from `VARCHAR(n)`); `REAL`, `FLOA`, `DOUB` → `number`; `BLOB` or no type → bytes (`format: byte`); anything else, such as `NUMERIC` or `DECIMAL`, → `number`, reported. |
| `UUID` (Turso) | `format: uuid`, stored as SRS stores uuids: 16 bytes. A value that is not a uuid stops the copy. |
| `JSON`, `JSONB` | A property with no `type`, which keeps any JSON value. Reported, so the schema can be given a shape. |
| `BOOL…` | `boolean`. |
| `DATE…`, `…TIME…` | `format: date-time`; text dates are converted to SRS timestamps, read as UTC when they carry no zone. Text that is not a date stops the copy. |
| `NOT NULL` | `required`. |
| Literal `DEFAULT` | `default`. Expressions such as `CURRENT_TIMESTAMP` are reported and left out. |
| Single-column integer or text primary key | `x-primary: true`: the key, kept as is. |
| Single-column `uuid` primary key | The row's own SRS `id`, keeping its value; reported when the column is not named `id`. |
| Composite primary key, or none | The table gets SRS's uuid `id`. A composite key's columns become required and unique together. Reported. |
| `UNIQUE` column or unique index | `x-unique`, or `x-unique-constraints` for several columns. |
| Single-column foreign key to a table's primary key | A `one` relation, labelled with the target table, with `foreignKey` set to the column and `onDelete` kept. To a `uuid` key, the column is left to the relation, which is `required` when the column is `NOT NULL`. |
| Other foreign keys | Kept as plain columns. Reported. |
| Views, triggers, indexes, `CHECK` constraints | Not imported. Reported. |

## Rows

- Every column keeps its value. The command converts only booleans, dates,
  bytes and uuids. It copies JSON as its text, after it checks that the text
  parses.
- The command compares names without case, as SQLite compares them. The Turso
  engine reports some names in lower case.
- The command copies the tables in dependency order, so every foreign key
  finds its row. Some rows of a table can refer to other rows of the same
  table. Then the table must have those rows in the order that the foreign key
  needs.
- The `--owner` user owns every row. Each row gets the default visibility of
  its schema: `private`, unless the schema gives another value. The owner can
  then share rows or open them up.
- The copy is one transaction: all of it lands, or none of it lands. The audit
  log records the copy of each table as an `import` by the owner.
- The tables must be empty. The command refuses a second run of `--data`.

## Open

- **Serving a database in place.** Should SRS also serve an existing database
  live, instead of a copy? If so, how can it add its columns without a
  problem for the other programs that use the database?
- **Keeping a copy in step.** Should `--data` be repeatable, and copy only the
  rows that changed since the last run?
- **Owners per row.** Can a source column (such as `created_by`) give the
  owners, by matching usernames?
