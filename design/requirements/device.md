---
style: ste
summary: >
  An app can carry SRS inside itself: the Rust server as a library, with its database in the app's own data folder, answering the app's screens without a network. It suits one person's app on one device, such as a phone, that wants SRS's schemas, relations, views, migrations and JSON:API but no server to run.
links: [http-api, api, migrations, requests]
---

# SRS on a device

Status: **Implemented** (roadmap v0.8.7 and v0.8.8): `crates/srs-server/src/device.rs`,
tested by `crates/srs-server/tests/device.rs`; the sample app in `apps/sample`,
checked by `apps/sample/check.ts`.

An app can carry SRS inside itself: the Rust server as a library, with its
database in the app's own data folder, answering the app's screens without a
network. It suits one person's app on one device, such as a phone, that wants
SRS's schemas, relations, views, migrations and JSON:API but no server to run.

## The library

`crates/srs-server` is a library as well as the `srs` program. An app depends
on it with `default-features = false`, which leaves out the allocator the
program uses, and opens a device store with its schema files, which it carries
inside itself:

```rust
let device = srs_server::device::Device::open(data_folder, &[("note.yaml", NOTE), ("tag.yaml", TAG)]).await?;
let answer = device.request("GET", "/note?page[size]=20", None).await;
// answer.status, answer.headers, answer.body: the JSON:API document
```

`Device::request` takes a method, a path with its query, and a body, and gives
the status, headers and body the HTTP API would give for the same request
([HTTP API](../architecture/http-api.md), [API reference](api.md)). Every resource route works
the same way; the catalog at `/` lists the resources. `Device::request_json`
takes the body as JSON instead of bytes. Requests are answered in the app's
own process: nothing listens on a port.

## The data folder

`Device::open` keeps everything in the folder it is given:

- `srs.db`, the database.
- `schema-state.json`, the schema the database was last migrated to.
- `device.json`, the device's OPAQUE server setup and its owner's id.

There is no `.srs` folder and no `init` step. On every open, the device builds
the schema from the system schemas and the app's schema files, plans the
migration from `schema-state.json` to it ([Migrations](../architecture/migrations.md)), runs the
statements in one transaction, and only then records the new state. A new
version of the app with changed schema files migrates the data it finds. A
schema file on a device cannot use `$ref` to another file.

## The owner

The first open creates one user, `owner`, who owns every row the app writes.
Every request from the app is made as that user; there is no registration,
password or login, since the app runs in the owner's own process on the
owner's own device. Access rules apply as on a server: rows are the owner's,
and resources the schemas mark `create: none` or read-only views refuse writes.

A local request counts as signed, so resources that require signed requests
(`x-access.signed`) work on a device; the audit log records such writes
without a retained signature, since there is none to keep
([Signed requests](../security/requests.md)).

## The sample app

`apps/sample` is a Tauri 2 app that embeds a device store: its screens are an
HTML page and TypeScript, and its Rust core opens the store in the app's data
folder and passes the screens' requests to it. It carries two schemas, notes
and tasks; it lists them from the catalog, and lists, creates, edits and
deletes rows, with a form built from each resource's attributes: a checkbox
for a boolean, a choice for an enum, a date picker for a date, a text area for
long text. Its README says how to run it and how to put it on a phone.

Tauri builds it for Linux, macOS and Windows desktops and for Android. CI
checks the screens, builds the Linux desktop app, and builds the Android app
as a debug-signed APK on every push. `apps/sample/bridge` serves the same
screens to a browser with a device store behind them, so `check.ts` can drive
them in headless Chrome without a webview.
