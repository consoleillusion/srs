---
style: ste
summary: >
  The JSON:API 1.0 routes that SRS generates for each exposed resource, the
  two transports that carry them, the account routes, and the request limits.
links: [implementation, authentication, accounts]
---

# HTTP API

Status: **Implemented** for both transports. The files are
`src/server/app/crud.ts`, `src/server/app/relationships.ts` and
`src/server/query.ts`. The tests are `conformance/http`,
`spec/jsonapi.test.ts`, `spec/get.test.ts` and `spec/post.test.ts`. The Rust
files are `crates/srs-server/src/api.rs` and `crates/srs-query/src/read.rs`,
and `conformance/http` checks them.

## Decision

SRS serves JSON:API 1.0, over Hono in TypeScript and over `axum` in Rust. SRS
generates the routes from the exposed resources in the built schema. There are
no per-resource controllers.

## Resource routes

```text
GET, HEAD   /                          resource catalog
GET, HEAD   /:type                     collection
POST        /:type                     create
GET, HEAD   /:type/:id                 one resource
PUT, PATCH  /:type/:id                 replace or update
DELETE      /:type/:id                 delete
GET, PATCH, POST, DELETE
            /:type/:id/relationships/:rel
GET, HEAD   /:type/:id/:rel            related resources
```

- Reads come from generated views. Writes go to base tables.
- Collections support pagination, sorting, filtering, sparse fieldsets and
  `include`. SRS applies the read access at every step.
- An unknown or unreadable resource returns `404`. Invalid input returns
  `400`. A constraint violation returns `409`.

## Transports

A client reaches the same routes in one of two ways. `SRS_TRANSPORT` selects
the way.

|  | **`noise`** | **`bearer`** |
| --- | --- | --- |
| Network | Any, including without TLS | TLS required |
| Wire format | Every request is `POST /noise` with an encrypted envelope | Ordinary HTTP with `Authorization: Bearer` |
| Signing | Every request after login | Per resource, with `x-srs-*` headers |
| Status | Implemented | Implemented |

The HTTP end-to-end tests drive the server over HTTP only. Thus they are the
conformance suite for any implementation
([Implementation plan](../engineering/implementation.md)).

`noise` is the default for the `serve` command. It is also the default for
`createApp` when the caller gives a key bundle. `SRS_TRANSPORT=bearer` selects
the bearer transport. In `noise` mode, the server answers only these routes in
the clear: `/healthz`, `/readyz`, `/noise/keys`, `/noise/handshake` and
`/noise`. The server refuses every other request, so no request can go to an
unencrypted route instead.

## Account routes

In the bearer transport, registration and login use a small plain-JSON
surface under `/key` ([Authentication routes](../requirements/authentication.md)).
In the Noise transport, they use the routes under `/account`. These routes
exist only inside a channel ([Accounts and login](../security/accounts.md)).

## Request limits

A body over the configured limit returns `413`. A request over the
per-client rate limit returns `429` with `Retry-After`. Responses have the
standard security headers. The server sends CORS headers only for configured
origins.
