---
style: ears
summary: >
  The requirements for the data model: the default columns of every table,
  the system schemas (user, groups, the hidden key store, roles, the audit
  log, nonces, limits, the schema catalog), join tables, views, foreign keys
  and hidden resources.
links: [access-control, authentication]
---

# Data model

Status: **Implemented** in the system schemas in `src/schema/system/`, which
`crates/srs-server/src/system.rs` builds into the Rust program, and in the
columns that `src/db/build/columns.ts` and `crates/srs-schema/src/columns.rs`
add. `spec/unit/db/build-schema-output.test.ts` checks them.

The generator makes every table in SRS from a JSON Schema. It adds the
default columns, derives relations and join tables, and creates one view for
each table. The system schemas define users, groups, the hidden key store,
roles, audit entries, request nonces, login limits, and the stored schema
catalog.

## Default columns

| **Column** | **Type** | **Rules** |
| --- | --- | --- |
| `id` |  |  |
| `blob` primary key |  |  |
| Defaults to `uuid7()`; exposed as a canonical UUID string |  |  |
| `updated_at` |  |  |
| `integer` timestamp |  |  |
| Defaults to the current time; refreshed by a trigger |  |  |
| `owner` |  |  |
| `blob`, nullable |  |  |
| Foreign key to `user.id`, indexed, `ON DELETE SET NULL` |  |  |

## Requirements: default columns

### Default columns on every table
The generator shall give every table, also every derived join table, the columns `id`, `updated_at` and `owner`.

### Visibility column
The generator shall give every exposed table a `visibility` text column with the values that its `x-access.visibility` allows and a SQL CHECK constraint, and it shall not give a hidden table this column.

See [Access control](../architecture/access-control.md).

### Id storage
The database shall store `id` as a UUIDv7 in a 16-byte blob, and the views shall format it as a canonical lowercase UUID string.

### Id in the API
The API shall use the canonical UUID string of `id` in documents and path parameters.

### Client ids
When a client supplies its own canonical UUID on create, the server shall use it as the `id`.

### Updated time
The database shall store `updated_at` as Unix milliseconds, and a trigger on each table shall set it to the current time on every update.

The generator leaves out `created_at`, because a UUIDv7 already contains a timestamp.

### Owner column
The `owner` column shall record which user owns a row, and shall be nullable, a UUID foreign key to `user.id` only, indexed on every table, declared with `ON DELETE SET NULL`, and exposed as a normal JSON:API attribute, not as a relation.

The column is nullable so that rows can exist before authentication or without an owner. `ON DELETE SET NULL` keeps the row when someone deletes a user. `owner` never references `user_group.id`.

### Owner of a user row
The `user` table shall have `user.owner` as a self-referencing foreign key to `user.id`.

Thus one user row can point at another without a special case in the generator.

### Owner is read-only
The server shall set `owner` to the signed-in creator and shall ignore a value that a client sends.

### Anonymous rows
When a caller creates a row without a session, the server shall leave the row without an owner.

Authorization is owner-based, with per-row visibility, shares, roles and inheritance. See [Access control](../architecture/access-control.md).

## System schemas

The system schemas are always loaded, also when the application schemas change.

### `user`

| **Column** | **Type** | **Notes** |
| --- | --- | --- |
| `username` |  |  |
| text |  |  |
| Unique, 1–100 characters |  |  |
| `email` |  |  |
| text |  |  |
| Optional, freeform, up to 255 characters (not used for registration, not unique, not verified) |  |  |
| `display_name` |  |  |
| text |  |  |
| Optional, up to 100 characters |  |  |
| `owner` |  |  |
| blob |  |  |
| Injected self-reference to `user.id` |  |  |

Relations:

- `groups`: many-to-many through `user_group_membership`;
- `keys`: one-to-many, but hidden in effect, because the `key` table is
  hidden.

### `user_group`

| **Column** | **Type** | **Notes** |
| --- | --- | --- |
| `name` |  |  |
| text |  |  |
| Unique, 1–100 characters |  |  |
| `description` |  |  |
| text |  |  |
| Optional, up to 500 characters |  |  |

### `key`

The `key` table is the persistent store for all authentication state.

Columns:

| **Column** | **Type** | **Meaning** |
| --- | --- | --- |
| `id` |  |  |
| blob |  |  |
| Key row UUID |  |  |
| `updated_at` |  |  |
| integer |  |  |
| Last update timestamp |  |  |
| `owner` |  |  |
| blob |  |  |
| Owning user, when known |  |  |
| `type` |  |  |
| text |  |  |
| `jwk`, `opaque_registration`, `opaque_login_state`, or `session` |  |  |
| `jwk` |  |  |
| text JSON |  |  |
| Server-side JWK or client public JWK, depending on type |  |  |
| `client_jwk` |  |  |
| text JSON |  |  |
| Client public JWK for login and session rows |  |  |
| `material` |  |  |
| text |  |  |
| OPAQUE registration record, login state, or session key |  |  |
| `expires_at` |  |  |
| integer |  |  |
| Expiry for temporary state |  |  |
| `consumed_at` |  |  |
| integer |  |  |
| When one-time state was consumed |  |  |
| `user_id` |  |  |
| blob |  |  |
| Foreign key to `user.id` |  |  |

Relations:

- `user`: `one`, foreign key `user_id`, `ON DELETE RESTRICT`.

#### Key row types

| **Type** | **Lifetime** | **`material`** | **`jwk`** | **`client_jwk`** |
| --- | --- | --- | --- | --- |
| `opaque_registration` (pending) |  |  |  |  |
| 10 minutes |  |  |  |  |
| Pending user metadata JSON |  |  |  |  |
| Client public JWK |  |  |  |  |
| — |  |  |  |  |
| `opaque_registration` (finished) |  |  |  |  |
| Permanent record |  |  |  |  |
| OPAQUE registration record |  |  |  |  |
| Client public JWK |  |  |  |  |
| — |  |  |  |  |
| `opaque_login_state` |  |  |  |  |
| 10 minutes |  |  |  |  |
| OPAQUE `serverLoginState` |  |  |  |  |
| Server private JWK |  |  |  |  |
| Client public JWK |  |  |  |  |
| `session` |  |  |  |  |
| 24 hours |  |  |  |  |
| Raw OPAQUE `sessionKey` |  |  |  |  |
| Server private JWK |  |  |  |  |
| Client public JWK |  |  |  |  |

### `schema`

| **Column** | **Type** | **Notes** |
| --- | --- | --- |
| `table_name` |  |  |
| text |  |  |
| Unique, 1–100 characters |  |  |
| `jsonschema` |  |  |
| text JSON |  |  |
| The stored schema document |  |  |

### `user_role`

| **Column** | **Type** | **Notes** |
| --- | --- | --- |
| `role` |  |  |
| text |  |  |
| Role name as used in `x-access.roles` |  |  |
| `user_id` |  |  |
| blob |  |  |
| Foreign key to `user.id`, required, `ON DELETE CASCADE` |  |  |

### `audit_log`

| **Column** | **Type** | **Notes** |
| --- | --- | --- |
| `actor` |  |  |
| blob |  |  |
| User who performed the action, when signed in |  |  |
| `action` |  |  |
| text |  |  |
| `create`, `update`, `delete`, `login`, or `login_failed` |  |  |
| `resource` |  |  |
| text |  |  |
| Resource type acted on |  |  |
| `resource_id` |  |  |
| blob |  |  |
| Id of the row acted on |  |  |
| `signature` |  |  |
| text |  |  |
| Request signature, when the request was signed |  |  |

### `request_nonce`

A hidden table of the nonces of signed requests, with a unique
`(session_id, nonce)` pair and an expiry. See
[Access control](../architecture/access-control.md).

### `auth_limit`

A hidden table of login rate-limit counters and lockouts. A string such as
`user:alice` is the key of each row.

## Requirements: system schemas

### Always loaded
The schema loader shall always load the system schemas.

### Registration creates the user
When a registration finishes, the server shall create the user row with the pre-generated UUID that OPAQUE used as the `userIdentifier`, and set `owner` to that same id.

### Groups
The `user_group` table shall have many users through the derived `user_group_membership` join table.

### Group shares
Where a resource is shareable, a group shall be able to receive shares on it.

### Groups and roles
The server shall not give a role through a group membership.

Roles come from `user_role`, and admins manage them. [Access control](../architecture/access-control.md) describes sharing and roles.

### Hidden key table
The `key` table shall be `"x-exposed": false`, so that it has no generic JSON:API resource, no public view and no catalog entry.

### Key access
The server shall reach the `key` table only through the auth routes.

### Key history
The `user` relation of `key` shall be `RESTRICT`, so that the deletion of a user with key rows fails until somebody removes those rows.

This rule is deliberate, for non-repudiation: the key history must stay attributable.

### Registration rows
The server shall store pending and finished registrations as rows with `type = 'opaque_registration'`.

### Pending registration
While a registration is pending, the `consumed_at` of its row shall be `NULL` and its `expires_at` shall be set.

### Finished registration
When a registration finishes, the server shall set `consumed_at`, set `expires_at` to `NULL`, and set `user_id`.

### Login state
When a login finishes successfully, the server shall set `consumed_at` on the one-time login state row and create a new `session` row in the same transaction.

### Schema catalog
The `schema` table shall be available for a schema catalog for the API and the AI workflow.

Nothing fills the table automatically yet.

### Role pairs
The `user_role` table shall have a unique `(user_id, role)` pair.

### Role management
The server shall let only admins create, read or delete `user_role` rows.

### Configured admins
The server shall give the `admin` role to every username in `SRS_ADMINS`.

### Audit rows
When the server makes an audited change, the server shall write the `audit_log` row in the same transaction as the change.

### Audit access
The `audit_log` table shall be append-only and readable by admins.

### Shared limits
The `auth_limit` table shall hold the login limits, so that every server process shares the same limits.

## Derived join tables

A many-to-many relation without an inverse `one` makes a join table. For
example, this relation makes `article_tag`:

```json
{
  "x-relations": {
    "tag": { "table": "tag", "column": "id", "cardinality": "many" }
  }
}
```

`article_tag` has these parts:

- `id`, `updated_at`, and `owner`;
- `article_id` and `tag_id`, both `NOT NULL`;
- foreign keys to the two endpoints;
- a unique constraint on the pair;
- its own trigger and view.

## Requirements: join tables

### Join-table names
The generator shall derive the name of a join table from its two endpoints, unless `through` gives the name.

### Duplicate join tables
The generator shall make only one join table from duplicate join-table declarations.

### Hidden join tables
If an endpoint table or the relation itself is hidden, then the generator shall hide the join table.

## Views

Every exposed table gets a `<table>_view` view. A view does these things:

- it exposes `id` and `updated_at`;
- it exposes the normal columns, also `owner`;
- it formats UUID blobs as canonical UUID strings;
- it formats JSON columns as JSON values;
- it embeds `one` relations as nested JSON objects;
- it embeds `many` relations as JSON arrays;
- it includes `null` for missing nullable UUIDs;
- it leaves out hidden columns and hidden relations.

## Requirements: views

### A view for each table
The generator shall create a `<table>_view` view for every exposed table.

### Reads from views
When the API answers a GET request, the API shall read views, never the base tables.

## Requirements: foreign keys and deletion

### Foreign keys on
When the application or the test harness opens its database, it shall run `PRAGMA foreign_keys = ON`.

Without this pragma, SQLite skips foreign-key checks and gives no warning.

### Owner deletion
The `owner` references shall use `ON DELETE SET NULL`.

### Key deletion
The `key.user` relation shall use `ON DELETE RESTRICT`.

### Join rows on delete
When a resource is deleted, the write layer shall remove its derived join-table rows, and the database shall enforce their endpoint foreign keys.

## Requirements: hidden resources

### Hidden tables
Where a table is `"x-exposed": false`, the generator shall remove it from the resource registry and catalog, the generated views and queries, the generic read, write and delete endpoints, and the relations of other resources that target it.

### The key table
The `key` table shall stay in the database, reachable only through the auth service and the `/key` routes.

See [Authentication routes](authentication.md).
