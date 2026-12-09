---
style: ears
summary: >
  The requirements for the JSON:API layer: the resource and key routes,
  content types, the catalog, query parameters, documents, writes, ids,
  errors, the owner attribute, signed requests in the bearer transport, and
  the failure responses.
links: [transport, authentication, access-control]
---

# API reference

Status: **Implemented** in `src/server/app/index.ts` and
`src/server/query.ts`. The Rust files are `crates/srs-server/src/app.rs` and
`crates/srs-server/src/api.rs`. `conformance/http` and `spec/jsonapi.test.ts`
check them. In the Noise transport, the channel carries the same routes and
documents ([Transport](../security/transport.md)).

SRS has a JSON:API 1.0 layer, the same in both implementations. SRS generates
the generic resource routes from the exposed tables in the built schema.
Authentication uses a small plain-JSON surface under `/key`.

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

The resource types are snake\_case table names. The built-in exposed
resources are:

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

`key` is absent on purpose. It is a hidden table with its own auth routes:

```text
POST    /key             start registration or login
GET     /key/:id         safe key status
HEAD    /key/:id         headers for key status
PATCH   /key/:id         finish registration or login
DELETE  /key/:id         delete a session or abort a flow
OPTIONS /key
OPTIONS /key/:id
```

[Authentication routes](authentication.md) gives the bodies, status codes and
flows.

## Requirements: requests and links

### Content type of a body
If a request with a body does not send `Content-Type: application/vnd.api+json`, then the server shall answer `415`.

### Accept header
If an `Accept` header allows JSON:API only with media type parameters, then the server shall answer `406`.

### Document links
The server shall give every document `jsonapi.version`, a top-level `links.self`, a `links.self` for each resource, and `self` and `related` links for each relationship.

### Collection links
The server shall give every collection the links `first`, `last`, `prev` and `next`.

### Options
The server shall answer `OPTIONS` on every path with the methods that the path allows.

## Content types

Generic JSON:API responses use:

```text
application/vnd.api+json
```

Auth success responses use plain JSON:

```text
application/json
```

## Requirements: content types

### Generic responses
The server shall send generic JSON:API responses as `application/vnd.api+json`.

### Auth successes
The server shall send auth success responses as `application/json`.

### All errors
The server shall send every error response, generic or auth, in the JSON:API error format as `application/vnd.api+json`.

## Catalog

`GET /` describes every exposed resource without a query of rows:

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

## Requirements: catalog

### Hidden parts
The catalog shall not show hidden tables, hidden columns or hidden relations.

### Session for the catalog
While the server enforces sessions, the catalog shall need a session too.

### Owner in the catalog
The catalog shall show the `owner` attribute on every exposed resource.

### Descriptions
The catalog shall give each resource a `description` with a `summary` (the description of the schema), its `access` (`read`, `create`, `signed`), the `type`, `required` and `readOnly` flags of each attribute with its limits (`format`, `enum`, `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`, `default`, `description`), and the target `type` and `cardinality` of each relationship.

With the descriptions, a client can write a valid document without the schema files.

## Query parameters

Collections support these parameters:

- `page[number]`: the 1-based page number. The default is `1`.
- `page[size]`: the rows on each page. The default is `20`, and the maximum is
  `100`.
- `page[total]=false`: leave out the total. The total costs a read of every
  matching row. Then `meta.page` has no `total` or `pages`, and `links` has no
  `last`. `links.next` is set when another page exists.
- `sort`: comma-separated fields. A `-` before a field sorts it in descending
  order.
- `filter[field]=value`: an equality filter. You can repeat it, as `AND`
  conditions.
- `filter[field][operator]=value`: the operators are `eq`, `ne`, `gt`, `ge`,
  `lt`, `le`, `in` and `nin` (comma-separated values), `contains`, `starts`,
  `ends`, and `null` (`true` or `false`).
- `fields[type]`: comma-separated attributes and relationship labels.
- `include`: comma-separated relationship paths for a compound document. A
  path such as `article.tag` includes each article, and then the tags of each
  article.

A `date-time` filter value is one of these forms:

- Unix time in milliseconds;
- an ISO 8601 date (`2024-01-02`), which is midnight UTC;
- an ISO 8601 date and time (`2024-01-02T03:04`), with optional seconds,
  fraction and `Z` or `±hh:mm`. Without an offset, the value is in the local
  time of the server.

JSON:API reserves `filter`, but it does not define operators. Thus this
operator syntax is the convention of SRS.

A filter field can follow relationships. `filter[tag.name]=news` keeps the
articles with at least one tag named `news`. `filter[article.tag.name][starts]=n`
follows two steps.

## Requirements: query parameters

### Filter values
The server shall convert each filter value to the column type and shall always pass it as an SQL parameter.

### Bad dates
If a `date-time` filter value has another form, or a part out of range such as 30 February, then the server shall answer `400`.

### Single resources
When a single-resource request has `fields[type]` or `include`, the server shall apply them, and when it has pagination or sorting parameters, the server shall accept them and ignore them.

### Related filters
The server shall allow a filter field to follow a maximum of three relationships, and every operator shall work the same way on a related field.

### Readable related rows
When a filter follows a relationship, the server shall consider only the related rows that the viewer can read.

Thus a filter can never show whether an unreadable row exists.

### Sort fields
The server shall allow sorting only by exposed base view columns.

### Filter fields
The server shall allow filtering by exposed base view columns and by related fields.

### Relationship labels
If a sort or a filter names a relationship label, then the server shall reject it, because a label is not an SQL column.

### Bad parameters
If `fields[...]` names an unknown field or resource type, or a parameter names an unknown relationship label, or a pagination value is out of range, then the server shall answer `400` with a JSON:API error whose `source.parameter` names the bad parameter.

### Include depth
The server shall include direct relationships for `include=tag`, and shall follow a path of up to three relationships for `include=article.tag`.

### Include every step
When an include path has several steps, the server shall include every resource on the path, so `article.tag` includes the articles and their tags.

### Include once
The server shall put a resource in `included` only one time, and never when the resource is already primary data.

### Include linkage
The server shall give an included resource relationship linkage only for the labels that continue a path through it.

### Include access
The server shall apply the read access of the viewer at each step of an include, so that an unreadable row is absent at any depth and its id does not appear in linkage.

### Hidden relations
If a request names a hidden relation, then the server shall refuse it, and the server shall hide every relation to a hidden table.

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

## Requirements: documents

### Single resource
The server shall put an object in `data` for a single-resource response, with no pagination `meta`.

### Attributes
The server shall put every exposed non-relational column except `id` in `attributes`, with `updated_at` and `owner`, and shall leave out foreign-key columns and relation labels.

### Relationships
The server shall put only resource identifier objects in `relationships`, with one identifier or `null` for a `one` relationship and an array for a `many` relationship.

Relationship links are not generated yet.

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

## Requirements: writes

### Create
When the server receives `POST /:type`, the server shall create the resource and answer `201` with a `Location` header.

### Client id on create
When a create has a canonical UUID in `data.id`, the server shall use it, and otherwise the database shall generate the id.

### Replace
When the server receives `PUT /:type/:id`, the server shall replace the resource, set omitted optional attributes to `null`, and clear omitted relationships.

### Update
When the server receives `PATCH /:type/:id`, the server shall update only the supplied attributes and relationships.

### Delete
When the server receives `DELETE /:type/:id`, the server shall remove the resource and its derived join-table rows, and then answer `204`.

### Head
When the server receives `HEAD`, the server shall answer with the same status and headers as `GET`, without a body.

### Options answer
When the server receives `OPTIONS`, the server shall answer `204` with an `Allow` header.

### Write validation
When the server receives a write, the server shall validate the resource type and the JSON:API document shape, the attribute names against the exposed attributes, and the relationship labels and identifier types.

### Attribute keywords
When the server receives a write, the server shall validate every validation keyword in the JSON Schema of each attribute, with types, enums, patterns, numeric ranges, string lengths, and nested objects or arrays.

### Required attributes
When the server receives a create or a `PUT`, the server shall enforce the required attributes, and a `PATCH` may omit them.

### Owner value
When a write has `owner`, the server shall check that it is a canonical UUID that references an existing user row.

### Relationship writes
When a write has a `one` relationship, the server shall write its foreign-key column, and when it has a `many` relationship through a join table, the server shall replace the rows of that table for the resource.

### Constraint violations
If a write breaks a constraint, then the server shall answer `409 Conflict`.

## Requirements: ids

### Stored ids
The database shall store UUIDv7 values as blobs, and the views shall format them as canonical lowercase UUID strings.

### Ids in the API
The API shall use those strings as JSON:API `id` values and as lookup values in `GET /:type/:id`.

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
| `200` | Successful read, update, or auth finish |
| `201` | Resource or auth flow created |
| `204` | Delete, `HEAD`, or `OPTIONS` with no body |
| `400` | Invalid query, document, attribute, key id, or auth body |
| `401` | Invalid, expired, consumed, or unknown auth state |
| `403` | An operation the caller may not do: on a row they can read, a create their role does not allow, or a change only the owner may make |
| `404` | Unknown resource, id, key, or route, or a row the caller cannot read |
| `409` | Unique or foreign-key constraint violation |
| `500` | Unexpected server failure |

## Requirements: the owner attribute

### Owner attribute
The `owner` attribute shall be a normal, read-only attribute on every exposed resource, and a nullable UUID foreign key to `user.id` with `ON DELETE SET NULL`.

### Owner on create
When a signed-in user creates a row, the server shall set `owner` to that user and ignore a value that the client sends.

### Anonymous owner
When a caller creates a row without a session, the server shall leave the row without an owner.

### Owner deletion
When someone deletes a user, the database shall set `owner` to `null` on the rows of that user.

[Access control](../architecture/access-control.md) gives the read and write access.

## Signed requests (bearer transport)

A resource can require a signature for each operation:

```json
"x-access": { "signed": ["create", "update", "delete"] }
```

`"signed": true` requires a signature for every write. A signed request adds
three headers to a session request:

| **Header** | **Value** |
| --- | --- |
| `x-srs-timestamp` | Unix time in milliseconds, within 60 s of the server clock |
| `x-srs-nonce` | 16–128 URL-safe random characters, never reused by a session |
| `x-srs-signature` | base64url Ed25519 signature, made with the private key whose public key was sent as `clientPublicKey` at login |

The signed message is these lines, joined by `\n`:

```text
srs-signature-v1
<METHOD>
<path with query string>
<session id, lowercased>
<timestamp>
<nonce>
<base64url SHA-256 of the body>
```

The browser-safe client signs when you ask it:

```ts
await client.post('/payment', payment, { signed: true })
```

The client API reference (TypeDoc) describes the client-side signing API.

## Requirements: signed requests

### Missing signature
If a request has no signature where the resource requires one, then the server shall answer `401`.

### Present signature
When a request has a signature, the server shall check it, also where the resource does not require one.

### Nonce storage
The server shall store each used nonce in `request_nonce` until it expires, so that nobody can replay a request.

### Optional client key
Where a login has no `clientPublicKey`, the session of that login shall not make signed requests.

`clientPublicKey` is optional at login.

## Failure behavior

| **Condition** | **Response** |
| --- | --- |
| No session where one is required | `401` |
| Invalid, expired, or consumed session | `401` |
| Missing or invalid signature when required | `401` |
| Signature timestamp outside the window | `401` |
| Reused nonce | `401` |
| Authenticated but not allowed | `404` for unreadable rows, `403` for a forbidden operation |
| Constraint violation | `409` |

