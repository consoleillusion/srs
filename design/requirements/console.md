---
style: ears
summary: >
  The requirements for the browser console: how to run it, its options, what
  it does for the server, the account, the explorer and the request log, how
  far you can trust it, and its tests.
links: [development, threat-model]
---

# Console

Status: **Implemented** in `src/console/`. The Rust program serves the same
page from `crates/srs-server/src/console.rs`.

The `console` command serves a browser page. With it, you can use a server
without writing a client: connect to it, register, log in, and read and change
resources.

## Running it

The quickest way, from the repository root:

```bash
bun run try
```

It starts a throwaway server and the console together. It prints a link with
the server URL and the fingerprint already filled in
([Development](../engineering/development.md)). Press *Connect*, then register.

To use a server of your own, do these steps:

1. Add the origin of the console to the settings of the server:
   `SRS_CORS_ORIGINS=http://127.0.0.1:5735`.
2. Restart the server.
3. Run the console:

```bash
bun src/cli.ts console      # bunx srs console where SRS is a dependency
./srs console               # the Rust program
```

4. Open `http://127.0.0.1:5735`.
5. Enter the server URL and the fingerprint that `init` printed.
6. Press *Connect*.

A link can fill in the URL and the fingerprint:
`http://127.0.0.1:5735/?server=http://10.0.0.5:5734&pin=srs1:…`.

| **Option** | **Meaning** |
| --- | --- |
| `--port` | Port of the page; `5735` by default. |
| `--host` | Address to listen on; `127.0.0.1` by default, so only this machine can open it. Use `0.0.0.0` to open it from another machine, and add that origin (`http://<address>:5735`) to `SRS_CORS_ORIGINS`. |

The page and the API are on different ports, so they are different origins.
Thus the browser needs `SRS_CORS_ORIGINS` to let the page call the server.

## Requirements: the console

### Secure client
The console shall use the same secure client as any application (`createSecureClient`), so that every request goes through the Noise transport and, after login, has a signature.

### CORS value
When the console starts, the console shall print the exact `SRS_CORS_ORIGINS` value that the server needs.

### Default address
The console shall listen on `127.0.0.1` by default, so that only this machine can open it.

### Server
When the user enters a URL and a fingerprint and presses *Connect*, the console shall connect to the server with that pinned fingerprint.

### Trust key from server
When the user presses *Trust key from server*, the console shall fill in the fingerprint that the server reports.

Use it only on a network that you trust, because pinning protects exactly this step.

### Key rotation
When the server shows a signed key rotation, the console shall update the pin.

### Account
The console shall let the user register, log in and log out.

### Strict mode
While a server is in strict mode, the console shall list its resources only after login.

### Stored values
The console shall keep the server URL, the fingerprint and the username in the browser between visits, and it shall not store the password.

### Explorer
When the user chooses a resource from the catalog and presses *List*, *Get*, *Create*, *Update* or *Delete*, the console shall run the matching JSON:API request.

### Template
When the user presses *Template*, the console shall fill in a document with the writable attributes and relations of the resource.

### Any request
The console shall send any other request with a method and a path, such as `/article?filter[status]=draft&include=author`.

### Request log
The console shall log every request with its status and time, and it shall show the full response body.

### Plain HTTP
Where a page is on plain HTTP and the browser does not give `crypto.subtle`, the console shall work with pure JavaScript cryptography.

## Trust

Your own machine serves the page. The page is only as trustworthy as the
origin that it comes from ([Threat model](../security/threat-model.md)). Do
not serve it over a network that you do not trust.

## Requirements: tests

### Browser test
The test `spec/browser.test.ts` shall run `bun run try` as a process and drive the console in headless Chrome through connect, register, create, update, list, a raw request, delete, logout and login.

### Two addresses
The browser test shall run one time on `127.0.0.1`, and one time on the LAN address of the machine over plain HTTP, where the page has no `crypto.subtle`.

### No Chrome
If the browser test finds no Chrome, then the browser test shall skip.

`CHROME_PATH` points the test at a Chrome.
