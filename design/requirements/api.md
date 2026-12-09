---
style: ste
summary: >
  SRS exposes a JSON:API 1.0 layer, the same from both implementations. Generic resource routes are generated from the exposed tables in the built schema. Authentication uses a small plain-JSON surface under `/key`.
links: [transport, authentication, access-control]
---

# API reference

Status: **Implemented** in `src/server/app/index.ts` and
`src/server/query.ts`, and in Rust in `crates/srs-server/src/app.rs` and
`crates/srs-server/src/api.rs`, checked by `conformance/http` and
`spec/jsonapi.test.ts`. In the Noise transport the same routes and documents
are carried inside the channel ([Transport](../security/transport.md)).

SRS exposes a JSON:API 1.0 layer, the same from both implementations. Generic resource routes are
generated from the exposed tables in the built schema. Authentication uses a
small plain-JSON surface under `/key`.

## Resource endpoints
```text
GET, HEAD /              resource catalog
GET, HEAD /:type         collection
POST /:type              create a resource
GET, HEAD /:type/:id     single resource
PUT /:type/:id           replace a resource
PATCH /:type/:id         update a resource
DELETE /:type/:id        delete a resource
GET, HEAD /:type/:id/:rel                 related resource or collection
GET, HEAD /:type/:id/relationships/:rel   relationship linkage
PATCH /:type/:id/relationships/:rel       replace the relationship
POST /:type/:id/relationships/:rel        add members (to-many)
DELETE /:type/:id/relationships/:rel      remove members (to-many)
OPTIONS on every path    advertised methods
```

Requests with a body must send `Content-Type: application/vnd.api+json`
(otherwise `415`). An `Accept` header that only allows JSON:API with media type
parameters gets `406`. Every document carries `jsonapi.version`, a top-level
`links.self`, a `links.self` per resource, and `self` and `related` links per
relationship. Collections add `first`, `last`, `prev`, and `next` links.

Resource types are snake\_case table names. The built-in exposed resources are:

```text
/user
/user_group
/user_role
/schema
/audit_log
/article
/chat
/feedback
/message
/note
/payment
/tag
```

`key` is deliberately absent. It is a hidden table with its own auth routes:

```text
POST    /key             start registration or login
GET     /key/:id         safe key status
HEAD    /key/:id         headers for key status
PATCH   /key/:id         finish registration or login
DELETE  /key/:id         delete a session or abort a flow
OPTIONS /key
OPTIONS /key/:id
```

See [Authentication routes](authentication.md) for bodies, status codes, and flows.

## Content types
Generic JSON:API responses use:

```text
application/vnd.api+json
```

Auth success responses use plain JSON:

```text
application/json
```

Auth errors still use the JSON:API error format. Every error response, generic
or auth, uses `application/vnd.api+json`.

## Catalog
`GET /` describes every exposed resource without querying rows:

```json
{
  "meta": {
    "resources": [
      {
        "type": "article",
        "attributes": ["updated_at", "owner", "heading", "subheading", "content"],
        "relationships": ["tag"]
      }
    ]
  }
}
```

Hidden tables, hidden columns, and hidden relations never appear in the catalog.
When the server enforces sessions the catalog needs one too.
The `owner` attribute appears on every exposed resource.


Each resource in the catalog also carries `description`: a `summary` (the
schema's description), its `access` (`read`, `create`, `signed`), each
attribute's `type`, `required` and `readOnly` flags with its limits (`format`,
`enum`, `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`, `default`,
`description`), and each relationship's target `type` and `cardinality`. That
is enough to write a valid document without reading the schema files.

## Query parameters
Collections support:

- `page[number]` — 1-based page number, default `1`;
- `page[size]` — rows per page, default `20`, maximum `100`;
- `page[total]=false` — leave out the total, which costs a read of every
  matching row; `meta.page` then has no `total` or `pages`, `links` no `last`,
  and `links.next` is set when another page exists;
- `sort` — comma-separated fields; prefix a field with `-` for descending;
- `filter[field]=value` — equality filter; repeatable as `AND` conditions;
- `filter[field][operator]=value` — `eq`, `ne`, `gt`, `ge`, `lt`, `le`, `in` and
  `nin` (comma-separated values), `contains`, `starts`, `ends`, and `null`
  (`true` or `false`). Values are converted to the column type and always passed
  as SQL parameters. A `date-time` value is Unix time in milliseconds or an ISO
  8601 date (`2024-01-02`, midnight UTC) or date and time (`2024-01-02T03:04`,
  with optional seconds, fraction and `Z` or `±hh:mm`; without an offset, the
  server's local time); any other value, or a part out of range such as 30
  February, returns `400`. JSON:API reserves `filter` but does not define operators, so
  this operator syntax is SRS’s own convention;
- `fields[type]` — comma-separated attributes and relationship labels;
- `include` — comma-separated relationship paths for a compound document. A path
  such as `article.tag` includes each article and then each article’s tags.

Single-resource requests accept `fields[type]` and `include`. Pagination and
sorting parameters are accepted but do not affect a single-resource response.

A filter field may follow relationships: `filter[tag.name]=news` keeps articles
with at least one tag named `news`, and `filter[article.tag.name][starts]=n`
follows two steps (at most three). Every operator works the same way on a
related field. Only related rows the viewer may read are considered, so a filter
can never reveal whether an unreadable row exists.

Sorting only allows exposed base view columns; filtering allows them and
related fields as above. Relationship labels
are not SQL columns and are rejected. Unknown fields or resource types in
`fields[...]`, unknown relationship labels, and out-of-range pagination values
return `400` with a JSON:API error whose `source.parameter` names the bad
parameter.

Include paths follow the JSON:API rules:

- `include=tag` includes direct relationships, and `include=article.tag` follows
  a path of up to three relationships;
- every resource on a path is included too, so `article.tag` includes the
  articles as well as their tags;
- a resource appears once in `included`, and never when it is already primary
  data;
- an included resource has relationship linkage only for the labels that
  continue a path through it;
- each step applies the viewer’s read access, so an unreadable row is absent at
  any depth, and its id is not leaked in linkage.

Hidden relations cannot be requested, and relations to hidden tables are hidden
automatically.

## Documents
A collection response:

```json
{
  "jsonapi": { "version": "1.0" },
  "data": [
    {
      "type": "article",
      "id": "0190c9d2-7c4a-7b3e-9a11-2f7a8f9b1c22",
      "attributes": {
        "updated_at": 1731092400000,
        "owner": null,
        "heading": "Hello",
        "subheading": null,
        "content": "..."
      },
      "relationships": {
        "tag": {
          "data": [
            { "type": "tag", "id": "0190c9d2-8d5b-7c4f-8b22-3a8b9a0c2d33" }
          ]
        }
      }
    }
  ],
  "included": [],
  "meta": {
    "page": { "number": 1, "size": 20, "total": 1, "pages": 1 }
  }
}
```

A single-resource response has an object in `data` and no pagination `meta`.

Attributes contain every exposed non-relational column except `id`, including
`updated_at` and `owner`. Foreign-key columns and relation labels are omitted.
Relationships contain resource identifier objects only; relationship links are
not generated yet. A `one` relationship is one identifier or `null`; a `many`
relationship is an array.

## Write operations
Write bodies are JSON:API resource objects:

```json
{
  "data": {
    "type": "article",
    "attributes": {
      "heading": "Hello",
      "subheading": "World",
      "content": "...",
      "owner": "0190c9d2-7c4a-7b3e-9a11-2f7a8f9b1c22"
    },
    "relationships": {
      "tag": {
        "data": [
          { "type": "tag", "id": "0190c9d2-8d5b-7c4f-8b22-3a8b9a0c2d33" }
        ]
      }
    }
  }
}
```

Behavior:

- `POST /:type` creates a resource and returns `201` with a `Location` header.
  A client may supply a canonical UUID `data.id`; otherwise the database
  generates one.
- `PUT /:type/:id` replaces a resource. Omitted optional attributes become
  `null`, and omitted relationships are cleared.
- `PATCH /:type/:id` updates only the supplied attributes and relationships.
- `DELETE /:type/:id` removes the resource and derived join-table rows, then
  returns `204`.
- `HEAD` returns the same status and headers as `GET` without a body.
- `OPTIONS` returns `204` with an `Allow` header.

Writes validate:

- the resource type and JSON:API document shape;
- attribute names against exposed attributes;
- every validation keyword in each attribute’s JSON Schema, including types,
  enums, patterns, numeric ranges, string lengths, and nested objects or arrays;
- required attributes for the request mode (`create`/`PUT` enforce them,
  `PATCH` may omit them);
- relationship labels and identifier types;
- `owner`, when present: it must be a canonical UUID and must reference an
  existing user row.

A `one` relationship writes its foreign-key column. A `many` relationship through
a join table replaces that table’s rows for the resource. Constraint violations
return `409 Conflict`.

## IDs
The database stores UUIDv7 values as blobs. Views format them as canonical
lowercase UUID strings. The API uses those strings as JSON:API `id` values and as
lookup values in `GET /:type/:id`.

## Errors
Errors use the JSON:API error format:

```json
{
  "errors": [
    {
      "status": "400",
      "title": "Bad Request",
      "detail": "Cannot sort by unknown field \"tag\"",
      "source": { "parameter": "sort" }
    }
  ]
}
```

Status codes:

| **Status** | **Meaning** |
| --- | --- |
| `200` |  |
| Successful read, update, or auth finish |  |
| `201` |  |
| Resource or auth flow created |  |
| `204` |  |
| Delete, `HEAD`, or `OPTIONS` with no body |  |
| `400` |  |
| Invalid query, document, attribute, key id, or auth body |  |
| `401` |  |
| Invalid, expired, consumed, or unknown auth state |  |
| `403` |  |
| An operation the caller may not do: on a row they can read, a create their role does not allow, or a change only the owner may make |  |
| `404` |  |
| Unknown resource, id, key, or route, or a row the caller cannot read |  |
| `409` |  |
| Unique or foreign-key constraint violation |  |
| `500` |  |
| Unexpected server failure |  |

## Owner attribute
`owner` is a normal attribute on every exposed resource and is read-only. It is a
nullable UUID foreign key to `user.id` with `ON DELETE SET NULL`.

- the server sets it to the signed-in creator;
- a value sent by a client is ignored;
- a row created anonymously has no owner;
- deleting the user sets the row’s `owner` to `null`.

Read and write access follow the rules in
[Access control](../architecture/access-control.md).

## Signed requests (bearer transport)
A resource can require signing per operation:

```json
"x-access": { "signed": ["create", "update", "delete"] }
```

`"signed": true` requires it for every write. Requests that are not signed when
signing is required fail with `401`. A signature that is present is always
checked, even where signing is not required.

Signed requests add three headers to a session request:

| **Header** | **Value** |
| --- | --- |
| `x-srs-timestamp` |  |
| Unix time in milliseconds, within 60 s of the server clock |  |
| `x-srs-nonce` |  |
| 16–128 URL-safe random characters, never reused by a session |  |
| `x-srs-signature` |  |
| base64url Ed25519 signature, made with the private key whose public key was sent as `clientPublicKey` at login |  |

The signed message is these lines joined by `\n`:

```text
srs-signature-v1
<METHOD>
<path with query string>
<session id, lowercased>
<timestamp>
<nonce>
<base64url SHA-256 of the body>
```

Used nonces are stored in `request_nonce` until they expire, which blocks
replay. `clientPublicKey` is optional at login; a session without one cannot
make signed requests.

The browser-safe client signs automatically when asked:

```ts
await client.post('/payment', payment, { signed: true })
```

See the client API reference (TypeDoc) for the client-side signing API.

## Failure behavior
| **Condition** | **Response** |
| --- | --- |
| No session where one is required |  |
| `401` |  |
| Invalid, expired, or consumed session |  |
| `401` |  |
| Missing or invalid signature when required |  |
| `401` |  |
| Signature timestamp outside the window |  |
| `401` |  |
| Reused nonce |  |
| `401` |  |
| Authenticated but not allowed |  |
| `404` for unreadable rows, `403` for a forbidden operation |  |
| Constraint violation |  |
| `409` |  |

