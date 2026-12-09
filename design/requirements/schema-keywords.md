---
style: ears
summary: >
  The requirements for schema files: file formats, nullable properties, the
  supported keywords and type mapping, default columns, keys, `x-exposed`,
  relations, authored views, schema changes on live data, templates, the
  meta-schema and the validation rules.
links: [api, data-model]
---

# Schema reference

Status: **Implemented**.

A schema is a JSON Schema object. User schemas live in `src/schema/`, and
system schemas live in `src/schema/system/`. The loader validates each file.
The builder derives tables, relations, views, and API resources.

## Requirements: file formats

### Extensions
The loader shall read schema files with the extensions `.json`, `.yaml` and `.yml`.

### JSON files
The loader shall read exactly one schema object from a `.json` file.

### YAML files
The loader shall read several schemas from a `.yaml` or `.yml` file, one for each `---` document, and shall name each schema by its own `title`.

Thus a file can have any name and hold any number of schemas.

### Folder depth
The loader shall read a schema folder one level deep and shall not load subdirectories.

### References
When the loader loads a schema, the loader shall resolve each `$ref` to another file or to `$defs`.

### Circular references
If references are circular, then the loader shall fail.

### Skipped files
The loader shall skip `*.test.json`, `*.test.yaml` and `*.test.yml` files, dotfiles, `README*` and `LICENSE*`.

### Unrecognized files
If a schema folder holds a file that the loader does not read and does not skip, then the loader shall fail and list every such file.

### Not a schema
If the top level of a `.json`, `.yaml` or `.yml` file is not a schema object with a `title` and either `properties` or `type: object`, then the loader shall fail, and name the file and, for YAML, the document number.

### Bad YAML
If a YAML file has a syntax error or has no documents, then the loader shall fail.

## Requirements: nullable properties

### Null unions
When a property has a union with `"null"`, such as `type: ["integer", "null"]`, the builder shall use its single non-null member (`integer`), recursively through nested `properties` and `items`.

### Nullability
The builder shall make a property nullable when `required` does not list it, and the server shall store `null` when a request leaves it out.

### Bad unions
If a union has two or more non-null types, or only `"null"`, then the builder shall fail and name the schema and the property.

## Supported keywords

| **Keyword** | **Effect** |
| --- | --- |
| `title` | Table name after snake\_case conversion; also drives the export name |
| `description` | Documentation only |
| `type` | Base SQLite type; must be `object` for a table |
| `properties` | Columns |
| `required` | `NOT NULL` constraints (default columns are always required) |
| `default` | Column default |
| `format` | Specialized type mapping (`uuid`, `date-time`, `byte`, `email`) |
| `enum` | Text column with enum typing |
| `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`, `multipleOf`, `items`, `properties`, `required` | Validation metadata; the full property schema is enforced on writes |
| `readOnly` | Standard JSON Schema: clients can read the attribute but writes to it are rejected with 400 |
| `x-unique` | Unique constraint |
| `x-primary` | Marks the property that identifies rows, in place of the generated `id` (see *Keys*) |
| `x-system` | Always-loaded system schema |
| `x-view` / `x-source` | Authored read-only view over a base table |
| `x-exposed` | `false` hides the table, property, or relation |
| `x-access` | Reads, creates, visibility, sharing, signing, roles, and audit |
| `x-relations` | Relation metadata |
| `x-unique-constraints` | Table-level unique constraints over column groups |
| `x-link-any` | Internal: allows a relation to reference rows the writer cannot read |
| `x-append-only` | `true` generates triggers that reject every `UPDATE` and `DELETE` on the table |

`additionalProperties: false` is the convention in this repository, but it is
not the only accepted value.

## Type mapping

| **JSON Schema** | **SQLite** |
| --- | --- |
| `string` | `text` |
| `string` with `format: uuid` | `blob`, default `uuid7()` when used as an ID |
| `string` with `format: date-time` | `integer` timestamp; a `default` must be an ISO 8601 date or date and time, as for filters ([HTTP API reference](api.md)) |
| `string` with `format: byte` | `blob` |
| `integer` | `integer` |
| `number` | `real` |
| `boolean` | `integer` boolean |
| `object` | `text` JSON |
| `array` | `text` JSON |
| no `type`: only `oneOf`, `anyOf` or `$ref` | `text` JSON; the value is checked against the schema |
| string `enum` | `text` with enum typing |
| `[T, "null"]` | collapses to `T`; nullability comes from `required` |

## Requirements: names and default columns

### Column names
The builder shall convert column names to snake\_case, and the API attribute names shall be the snake\_case column names.

### Default columns
When a table does not declare `id`, `updated_at` or `owner`, the builder shall add it: `id` as the UUID primary key, `updated_at` as a timestamp, and `owner` as a nullable UUID foreign key to `user.id`.

[Data model](data-model.md) gives their meaning.

### Declared default columns
When a schema declares `id`, `updated_at` or `owner`, the builder shall keep the declared position and the type rules.

### Owner type
The `owner` column shall stay a UUID column.

## Keys

A table has its generated `id` as its key, unless one property has
`x-primary: true`. That property then replaces `id`. It is the primary key of
the table, and its value is the resource id in URLs and documents.

```yaml
properties:
  customer_no:
    type: integer
    x-primary: true
```

| **Key type** | **New rows** | **Ids in the API** |
| --- | --- | --- |
| `integer` | Assigned by the database (the next number) unless the client sends `data.id` | Decimal digits as a string: `"42"` |
| `string` | The client must send `data.id`; a duplicate is 409 | The text itself, 1 to 255 characters |
| `string`, `format: uuid` | Generated, as for `id` | A canonical UUID |

## Requirements: keys

### Key is not an attribute
The API shall show the key only as the resource id, and the catalog shall not list it.

### Key use
The builder and the server shall use the key in relations, join tables, share tables, filters across relations and the audit log.

### Relation column
The `column` of a `one` relation shall default to the key of the target table, and its foreign key column shall take the type of the key.

### Stable tables
When the builder builds the same schemas again, the builder shall make the same table, so that two runs of `init` change nothing.

The schema file holds the key, which makes this possible.

### One key
The builder shall allow only one `x-primary` property, which must be an integer or a string (with `uuid` as the only allowed format), in a table without a column named `id`.

### Keys and views
An authored view shall need a base table with `id` as its key.

## `x-exposed`

`x-exposed` defaults to `true`. When it is `false`, the declaration is removed
from the public surface.

### Tables

```json
{
  "title": "Key",
  "type": "object",
  "x-exposed": false,
  "properties": { "...": "..." }
}
```

A hidden table has these properties:

- it has no registry resource and no catalog entry;
- it has no generated public view;
- nobody can read, create, update or delete it through the `/:type` routes;
- it is absent from the relations of other resources.

The table and its data still exist. An application service, such as the auth
service, can access it directly.

### Properties

```json
{
  "properties": {
    "internal_note": {
      "type": "string",
      "x-exposed": false
    }
  }
}
```

A hidden property is absent from generated views, serializers, query fields
and write validation. It is still in the table, and trusted server code can
read or write it.

### Relations

```json
{
  "x-relations": {
    "audit": {
      "table": "audit_log",
      "column": "id",
      "cardinality": "many",
      "x-exposed": false
    }
  }
}
```

A hidden relation is absent from the registry, the serializers and `include`
validation.

## Requirements: x-exposed

### Relations to hidden tables
The builder shall hide every relation that targets a hidden table.

### Hidden join tables
The builder shall hide a derived join table when either endpoint or the relation is hidden.

### Boolean value
If `x-exposed` on a table, a property or a relation is not a boolean, then the builder shall fail.

## Relations

Relations are under `x-relations`.

```json
{
  "x-relations": {
    "member": {
      "table": "user",
      "column": "id",
      "cardinality": "one",
      "foreignKey": "member_id",
      "onDelete": "set null"
    },
    "groups": {
      "table": "user_group",
      "column": "id",
      "cardinality": "many",
      "through": "user_group_membership",
      "onDelete": "cascade"
    }
  }
}
```

### Relation fields

| **Field** | **Meaning** |
| --- | --- |
| `table` | Target table |
| `column` | Target column, default the target table's key (`id`, or its `x-primary` property) |
| `cardinality` | `one` or `many` |
| `foreignKey` | Optional foreign-key column override for `one` |
| `through` | Optional join-table name override for `many` |
| `required` | For `one`: the foreign key is `NOT NULL`. For `many`: the relation always keeps at least one member |
| `onDelete` | Foreign-key delete action |
| `onUpdate` | Foreign-key update action |
| `x-exposed` | `false` hides the relation |

`x-link-any` is an internal escape hatch for system resources.

### `one` relation

A `one` relation adds a foreign-key column when the column does not exist. The
default column name is `<target_table>_<target_column>`, for example `user_id`
for `user.id`. `foreignKey` gives another name.

### `many` relation

A `many` relation without `through` makes a derived join table, with the name
of the sorted endpoint pair, for example `article_tag`. The join table has:

- `id`, `updated_at`, and `owner`;
- both endpoint foreign keys, `NOT NULL`;
- a unique constraint on the endpoint pair;
- a trigger and a view.

A `many` relation with `through` uses the named join table, and does not
derive a new one.

## Requirements: relations

### Link any
The builder shall allow `x-link-any` on a `many` relation only with a `through` join table.

Inverse-one relations rewrite the target rows. Thus a link outside the scope of the writer would let it take over the row of another user.

### One relation column
The foreign-key column of a `one` relation shall follow the type of the target key (UUID by default), shall have an index, and shall be `NOT NULL` when `required: true`.

### One relation target
The target table and the target column of a `one` relation shall exist, and the target column shall be a key column.

### Delete and update rules
The builder shall pass `onDelete` and `onUpdate` through to the generated foreign key.

### Owner foreign key
The builder shall add `owner` separately, and it shall always reference `user.id` with `ON DELETE SET NULL`.

### Required many
Where a `many` relation has `required: true`, the server shall refuse with `400`, naming the relationship, a create or a `PUT` without a member, and a `PATCH` or a relationship request that leaves no member.

### Last related row
When someone deletes the last related row itself, the server shall allow the delete, and its join rows shall go with it.

### Self-referential relations
When a many-to-many relation refers to its own table, the builder shall derive a join table named `<table>_<label>` (unless `through` gives a name), with the column `<table>_id` for this side and `related_<table>_id` for the target.

### Direction
A self-referential relation shall list the rows where this row is on the `<table>_id` side.

Thus the relation is directed, and it is not symmetric unless you make it so.

### Deduplication
The builder shall make one join table for each endpoint pair, so that two schemas that declare the same many-to-many relation give one join table.

### Conflicting names
If two declarations give different `through` names for the same pair, then the builder shall fail.

## Views

A schema with `x-view: true` is an authored, read-only resource over a base
table. It is in the same folder as the tables, but it is not a table. Its
database object is a `SELECT` view named `snakeCase(title)`.

```json
{
  "title": "Article Card",
  "type": "object",
  "x-view": true,
  "x-source": "article",
  "properties": {
    "id": { "type": "string", "format": "uuid", "x-source": "article.id" },
    "owner": {
      "type": "string",
      "format": "uuid",
      "x-source": "article.owner"
    },
    "visibility": { "type": "string", "x-source": "article.visibility" },
    "heading": { "type": "string", "x-source": "article.heading" },
    "author_name": { "type": "string", "x-source": "article.author.name" },
    "author": { "type": "object", "x-source": "article.author" },
    "tags": { "type": "array", "x-source": "article.tag" }
  }
}
```

| **Keyword** | **Where** | **Meaning** |
| --- | --- | --- |
| `x-view` | Top level | Marks the schema as an authored view; must be a boolean |
| `x-source` | Top level | The base table the view selects from |
| `x-source` | Property | A `<base>.<path>` path to a column or relation |

The repository has `src/schema/article_card.yaml` as a working example.

## Requirements: views

### No table for a view
The builder shall not create a table, a trigger, a join table or a share table for a view.

### Discriminator
The builder shall read a top-level `x-source` only on a schema with `x-view: true`, and shall ignore it on a table.

### Property sources
Every property of a view shall have an `x-source` whose path starts with the base table.

### Column paths
A column path shall follow only to-one relations, such as `article.author.name`, and the builder shall reject a path that crosses a to-many relation, such as `article.tag.name`, because it would make an array of scalars.

Expose the relation itself instead.

### Attributes and relationships
The builder shall make a property whose path ends at a column an attribute, and a property whose path ends at a relation a JSON:API relationship, embedded as a JSON object (`one`) or a JSON array (`many`).

### To-many properties
A property that names a to-many relation shall have `type: array`.

### Direct relations
A relation-valued property shall name a relation of the base table, such as `article.tag`, and the builder shall reject nested relation values.

Filters and related reads know only the relations of the base row.

### Read policy
A view shall keep the read policy of its base table, and it shall not set `read` to `public` on a session-only base or drop the `signed` and `roles` restrictions of the base.

A view can make access stricter.

### Mandatory columns
A view shall expose `id`, `owner` and `visibility` directly from `<base>.id`, `<base>.owner` and `<base>.visibility`, with `format: uuid` for `id` and `owner`.

Row scoping reads them from the view.

### No x-relations
The builder shall reject `x-relations` on a view, because a view declares its relations as properties.

### Read-only views
The builder shall reject `x-access.shareable`, `x-access.inherit` and any `x-access.create` other than `none` on a view, and the server shall serve `GET`, `HEAD` and `OPTIONS` and answer `405` to writes.

### Exposed sources
A view shall read only exposed tables, columns, relations and join tables.

### View names
The name of a view shall not be the name of a table, a generated `<table>_view`, or another authored view.

## Complete example

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "Article",
  "type": "object",
  "additionalProperties": false,
  "description": "A blog article",
  "properties": {
    "heading": { "type": "string", "minLength": 2, "maxLength": 100 },
    "subheading": { "type": "string", "minLength": 1, "maxLength": 100 },
    "content": { "type": "string" }
  },
  "x-relations": {
    "tag": {
      "table": "tag",
      "column": "id",
      "cardinality": "many",
      "x-exposed": true
    }
  }
}
```

This schema makes:

- the `article` table with `id`, `updated_at`, `owner`, and the declared
  columns;
- the `article_tag` join table;
- `article_view` with a `tag` JSON array;
- `article_tag_view`;
- the `/article` JSON:API resource with a `tag` relationship;
- an `owner` attribute on `/article`.

## Changing a schema that already has data

A change to the definition of a table rebuilds that table. The migration
creates a new table, copies the columns that are in the old and the new
definitions by name, and drops the old table. Each migration runs in one
transaction, so a failed migration changes nothing.

Before you run `init` against a schema change for a database with real data,
do these steps:

1. Make a backup with the `backup` command.
2. Read the generated SQL in `.srs/migrations/`.

| **Change** | **Effect on existing rows** |
| --- | --- |
| Add an optional column | Kept; the new column is null, or its `default`. |
| Add a required column with a `default` | Kept; the new column takes the default. |
| Add a required column without a `default` | The migration fails if the table has rows, and nothing changes. Add it as optional, fill it in, then make it required. |
| Remove a column | Its values are dropped. |
| Rename a column | The same as removing one and adding another: the old values are dropped. Add the new column, copy the values, then remove the old one. |
| Rename a resource (`title`) | A new, empty table is created and the old one is dropped with its rows. |
| Remove a resource | Its table is dropped with its rows. |
| Change a column's `type` or `format` | Values are copied as stored; check they still suit the new type. |
| Tighten a constraint (`x-unique`, `enum`, required, visibility values) | The migration fails if existing rows break it, and nothing changes. |
| Change a relation from `one` to `many` (or back) | The foreign-key column or join table is replaced; existing links are lost. |
| Change `x-access`, `x-exposed`, descriptions or limits enforced only on writes | No data change. |

`spec/unit/db/schema-changes.test.ts` tests these behaviours.

## Templates

`templates/` holds schema folders for common patterns. Copy one into a project
and run `init` on it. Each one has an end-to-end test
(`spec/templates.test.ts`).

| **Template** | **Pattern** |
| --- | --- |
| `owned-notes` | Private rows only their owner can read or change; the default, with no `x-access`. |
| `shared-documents` | Rows the owner shares with users or groups, read-only or editable; every change audited. |
| `public-catalog` | Rows anyone can read, that only holders of an `editor` role can create or change; a to-one relation between two resources. |
| `chat` | A shareable parent whose children inherit read access from it (`x-access.inherit`). |

## Meta-schema

The loader checks each schema against the meta-schema in
`src/db/meta-schema.ts` before the builder builds it. The meta-schema accepts
the standard JSON Schema keywords in this chapter and the SRS keywords above,
and nothing else. Thus a typo such as `requried` or `x-acess` stops the build:

```text
schemas/book.yaml: document 1: invalid schema
  /properties/title/maxLenght: unsupported keyword "maxLenght"
  /x-access/read: must be one of "session", "public"
```

## Requirements: validation

### Before SQL
The builder shall do all these checks before it generates or executes any SQL.

### Validation failures
If any of these conditions is true, then the builder shall fail: a title is missing or duplicate; a table name is duplicate; two columns normalize to the same name; more than one primary key is declared; `owner` has a non-UUID format.

### Relation failures
If any of these conditions is true, then the builder shall fail: a `one` relation targets a missing table or column; a relation foreign-key column does not exist; two join tables conflict; an inverse-one `many` relation uses `x-link-any`.

### Other failures
If a unique constraint references an unknown column, or `x-exposed` is not a boolean, or a table has more than one `x-primary` property, a key that is not an integer or a string, or both a key and an `id` column, then the builder shall fail.

### View failures
If an authored view is missing `x-source` or a property `x-source`, or its path names a hidden table, column or relation, then the builder shall fail.

### View shape failures
If an authored view has a relation property that names a relation reached through another relation, or a column property that crosses a to-many relation, then the builder shall fail.

### View access failures
If an authored view does not expose `id`, `owner` and `visibility` from its base row, uses the wrong format, is shareable, inherits access, is creatable, or reuses a table, generated-view or authored-view name, then the builder shall fail.
