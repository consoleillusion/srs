---
style: ears
summary: >
  The requirements for SRS inside an app on one device: the library and its
  request API, the data folder and its migrations, the single owner, local
  signed requests, and the Tauri sample app.
links: [http-api, api, migrations, requests]
---

# SRS on a device

Status: **Implemented** (roadmap v0.8.7 and v0.8.8) in
`crates/srs-server/src/device.rs`, tested by
`crates/srs-server/tests/device.rs`. The sample app is in `apps/sample`, and
`apps/sample/check.ts` checks it.

An app can carry SRS inside itself: the Rust server as a library, with its
database in the app's own data folder. It answers the app's screens without a
network. It suits an app for one person on one device, such as a phone, that
wants the schemas, relations, views, migrations and JSON:API of SRS, but no
server to run.

## The library

`crates/srs-server` is a library and also the `srs` program. An app depends on
it with `default-features = false`, which leaves out the allocator of the
program. The app opens a device store with the schema files that it carries
inside itself:

```rust
let device = srs_server::device::Device::open(data_folder, &[("note.yaml", NOTE), ("tag.yaml", TAG)]).await?;
let answer = device.request("GET", "/note?page[size]=20", None).await;
// answer.status, answer.headers, answer.body: the JSON:API document
```

The data folder holds three files:

- `srs.db`, the database.
- `schema-state.json`, the schema that the database was last migrated to.
- `device.json`, the OPAQUE server setup of the device and the id of its
  owner.

There is no `.srs` folder and no `init` step.

## Requirements: the library

### Library build
The `srs-server` crate shall build as a library, and its default `mimalloc` feature shall be the only part that an app can leave out with `default-features = false`.

### Request answers
When an app calls `Device::request` with a method, a path with its query, and a body, the device store shall return the status, headers and body that the HTTP API returns for the same request.

See [HTTP API](../architecture/http-api.md) and [API reference](api.md).

### Every resource route
The device store shall answer every resource route of the HTTP API, and the catalog at `/` shall list the resources.

### JSON bodies
When an app calls `Device::request_json`, the device store shall take the body as JSON instead of bytes.

### No port
The device store shall answer requests in the process of the app and shall not listen on a port.

## Requirements: the data folder

### Data folder contents
The device store shall keep `srs.db`, `schema-state.json` and `device.json` in the folder that `Device::open` receives.

### Schema on open
When `Device::open` runs, the device store shall build the schema from the system schemas and the schema files of the app.

### Migration on open
When the built schema differs from `schema-state.json`, the device store shall plan the migration ([Migrations](../architecture/migrations.md)) and run its statements in one transaction.

### Recorded state
When the migration transaction commits, the device store shall record the new state in `schema-state.json`.

### New app version
When a new version of the app opens the folder with changed schema files, the device store shall migrate the data that it finds.

### No references between files
The device store shall not resolve a `$ref` from one schema file to another file.

## Requirements: the owner

### First open
When `Device::open` runs on a folder without `device.json`, the device store shall create one user, `owner`, who owns every row that the app writes.

### Requests as the owner
The device store shall make every request from the app as the owner, with no registration, password or login.

The app runs in the owner's own process on the owner's own device, so a login adds nothing.

### Access rules
The device store shall apply the access rules as a server does: rows belong to the owner, and resources that the schemas mark `create: none`, and read-only views, refuse writes.

### Local requests are signed
The device store shall count a local request as signed, so that resources that require signed requests (`x-access.signed`) work on a device.

### Audit without a signature
When a local request writes to an audited resource, the device store shall record the write in the audit log without a retained signature.

There is no signature to keep ([Signed requests](../security/requests.md)).

## Requirements: the sample app

### Sample app
The repository shall contain `apps/sample`, a Tauri 2 app whose screens are an HTML page and TypeScript, and whose Rust core opens a device store in the data folder of the app and passes the requests of the screens to it.

### Sample resources
The sample app shall carry two schemas, notes and tasks, and shall list them from the catalog.

### Sample screens
The sample app shall list, create, edit and delete rows, with a form built from the attributes of each resource.

### Sample form fields
The sample form shall show a checkbox for a boolean, a choice for an enum, a date picker for a date, and a text area for long text.

### Sample README
The sample app shall have a README that says how to run the app and how to put it on a phone.

### Sample builds
The sample app shall build with Tauri for Linux, macOS and Windows desktops and for Android.

### Sample checks in CI
When a commit is pushed, CI shall check the screens of the sample app, build the Linux desktop app, and build the Android app as a debug-signed APK.

### Test bridge
The sample app shall have `apps/sample/bridge`, which serves the same screens to a browser with a device store behind them, so that `check.ts` can drive the screens in headless Chrome without a webview.
