---
style: ste
summary: >
  The threat model of the Noise transport: the deployment it assumes, what the
  client must trust, the attackers, the properties that must hold against
  each attacker, and what is outside the model.
links: [status, transport#server-keys, lifecycle#server-key-rotation, access-control, lifecycle#forgotten-password, roadmap]
---

# Threat model

Status: **Implemented**. The Noise transport follows this model, and the
attack tests check each property
([Status and verification](../delivery/status.md)): `conformance/protocol`,
`spec/noise-handshake.test.ts`, `spec/noise-strict.test.ts` and
`spec/authorization-isolation.test.ts`.

## Deployment assumed

SRS runs on a network that the operator does not fully trust, possibly without
TLS. Before first contact, each client gets the fingerprint of the server's key
([Server keys](transport.md#server-keys)).

## Trust, in short

Security without TLS depends on three things that the client must get right.
Each one replaces a part of what TLS does.

- **The pinned fingerprint.** `init` prints the server's fingerprint
  (`srs1:…`). The client gets it by a trusted path before it first connects.
  For example, the fingerprint is built into an app, typed from the
  operator's screen, or read from a QR code. From the first message, with
  registration, the Noise handshake then proves that the other end holds that
  key. The client trusts nothing on first use.
- **Trust on first use.** A client that takes the fingerprint from the
  network instead (the console's *Trust key from server*) trusts on first
  use. An active attacker who is present at that moment can be the server for
  that client.
- **The client code.** The guarantees hold only while genuine client code runs
  the protocol. An attacker can replace code that comes over the untrusted
  network, and then read the password as the user types it. Thus client code
  must arrive by a trusted path
  ([Outside the model](threat-model.md#outside-the-model)). TLS closes this
  gap for web pages.
- **The device.** Malware on the client's device sees what the user sees.

When these three are right, these things are true:

- SRS encrypts every later message to the pinned server.
- The user's key signs every request after login.
- A server key can change only by a transition that the old key signs
  ([Server key rotation](lifecycle.md#server-key-rotation)).

The protocol proves the channel and the signatures. It does not prove who a
person is: anyone who can reach the server can register an account. Access
control decides which accounts can do what
([Access control](../architecture/access-control.md)).

## Attackers

| **Attacker** | **Can** |
| --- | --- |
| Passive network | Read every packet between client and server. |
| Active network | Read, drop, delay, reorder, replay, alter and inject packets; impersonate either end at the network layer. |
| Malicious client | Send any bytes to any route; hold a valid account. |
| Database thief | Read a copy of the database, including backups. |
| Server key thief | Hold the server's private keys. |
| Dishonest operator | Run modified server code and write to the database, then claim a user signed something. |

## Properties required

| **Property** | **Holds against** |
| --- | --- |
| Passwords are never learnt and cannot be guessed offline | All of the above. The database thief needs the server's OPAQUE key and still only gets online guesses. |
| Requests and responses are confidential | Passive and active network. |
| Requests and responses cannot be altered, replayed, reordered undetected, or moved between sessions | Active network. |
| The client is talking to the real server | Active network, as long as the pinned key is genuine. |
| A request comes from the user it claims | Active network, malicious clients, database thief. |
| A retained signature proves the user's key signed it | Dishonest operator, for signatures made before any admin reset of that user ([Forgotten password](lifecycle.md#forgotten-password)). |
| Past traffic stays secret after key theft | Server key thief: forward secrecy through ephemeral keys. |
| Login rate limits cannot be bypassed by forging an address | Malicious client. |

## Outside the model

- **Client code that comes over the untrusted network.** A browser can load
  the application's JavaScript over plain HTTP. Then an active attacker can
  replace the code and read the password as the user types it. No transport
  protects code that the attacker writes.
- **Trusted paths for client code.** Under `noise`, client code must arrive by
  a trusted path. Examples are a Bun or Node program, a CLI, a desktop app, a
  browser extension, and a web app from a trusted origin.
- **Plain-HTTP pages.** Browsers on plain-HTTP pages do not have
  `crypto.subtle`. Thus the client does not use it. Its protocol runs as
  WebAssembly, or as pure-JS primitives (`@noble/curves`, `@noble/ciphers`,
  `@noble/hashes`) where the runtime has no WebAssembly. Random values come
  from `crypto.getRandomValues`.
- **A compromised client device.** Malware on the device can use an unlocked
  session.
- **Traffic analysis.** The sizes and the timing of requests are visible.
- **Denial of service.** An active attacker can always drop traffic.
- **Registration before the client pins the key.** The pinned key is the trust
  anchor. A client with a wrong fingerprint talks to the holder of that key.
- **A quantum computer.** X25519, Ed25519 and OPAQUE are classical. Someone
  who records traffic today can decrypt it when a large quantum computer
  exists. Such a computer can also forge signatures. Hybrid post-quantum
  algorithms are planned for v2.0 ([Roadmap](../delivery/roadmap.md)).
