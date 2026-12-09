---
style: ste
summary: >
  Encrypted fields (specified, not built): how the client encrypts a property
  with `x-encrypted: true`, the keys, the field format, sharing and its
  limits, password changes and recovery, and what this does not protect.
links: [accounts, access-control, lifecycle#forgotten-password, requests, threat-model]
---

# Encrypted fields

Status: **Specified**. It comes after v1.0 (roadmap v1.3). Nothing here changes
the v1 wire format: it adds new labels beside it (D056).

## Decision

A schema can mark a string property `x-encrypted: true`. The client encrypts
that property before it sends a row, and decrypts it after it reads a row.
Thus the database, the server and anyone who copies either one hold only
ciphertext. Transport encryption (Noise or TLS) protects data while it
travels. This feature protects data where SRS keeps it. It works the same
over either transport.

The server cannot read, filter, sort or validate an encrypted value beyond
its envelope. All the other parts of the row stay in the clear: its id,
owner, visibility, relations and other attributes. Thus access control,
sharing and relations work as they do today.

## Keys

| **Key** | **Held** | **Purpose** |
| --- | --- | --- |
| Encryption key pair | one X25519 pair per user. The public half is stored in the clear; the private half is stored wrapped | Receives row keys. Created with the account, or at first use. |
| Wrap key | derived on the client, never stored | `HKDF-SHA256(export_key, info = "srs-encryption-wrap-v1")` from the OPAQUE export key ([Accounts and login](accounts.md)). Wraps the private half. |
| Row key | one random 32-byte key per row that has encrypted fields; stored only wrapped | Encrypts that row's fields. |

- The wrap key wraps the private encryption key as it wraps the identity key:
  XChaCha20-Poly1305 under the wrap key, with the associated data
  `"srs-encryption-key-v1" ‖ user id ‖ public key`.
- The client **seals** a row key to the public key of each reader. It makes an
  ephemeral X25519 key pair. The sealing key is
  `HKDF-SHA256(shared secret, info = "srs-row-key-v1" ‖ ephemeral public ‖ recipient public)`.
  The cipher is XChaCha20-Poly1305 with the associated data
  `table ‖ row id ‖ recipient user id`.
- The client seals the owner's own copy to the owner in the same way. Thus one
  rule applies to everyone.
- Sealed row keys live in a derived table `<table>_row_key` (row, user, sealed
  key). SRS creates this table for every table with an encrypted property.
  Only the user to whom a copy is sealed can read that copy.

## Fields

- A field key is `HKDF-SHA256(row key, info = "srs-field-v1" ‖ table ‖ column)`.
- The stored value is `srs-enc-v1:`, then the base64url of a 24-byte nonce and
  the XChaCha20-Poly1305 ciphertext. The associated data is
  `table ‖ column ‖ row id`. Because of the row id and the column, a
  ciphertext that someone moves to another row or column does not decrypt.
- A row with encrypted fields has a uuid key that the client makes (`data.id`
  on create). Thus the client knows the row id before it encrypts.
- The server checks only that the value has the form of the envelope. The
  server refuses the other keywords of the schema on an encrypted property
  (`maxLength`, `pattern`, `enum`), because it cannot check them. A filter or
  a sort on an encrypted property returns `400`.

## Sharing and its limits

- When an owner shares a row ([Access control](../architecture/access-control.md)),
  the sharer's client also seals the row key to the new reader. The client
  reads the reader's public key and writes the sealed copy. A share without
  its key gives access to the clear columns only.
- When the owner removes a share, the server deletes the reader's copy. But the
  reader can have kept the row key. To lock the reader out of later changes,
  the owner's client encrypts the row again under a new row key.
- Groups: a share with a group seals the key to each member at that moment.
  A member who joins later needs a key holder to seal the key to the member.
  **Open.**

## Password change, reset and recovery

- A password change wraps the private encryption key again under the new wrap
  key. The client does not encrypt the data again.
- An admin password reset ([Forgotten password](lifecycle.md#forgotten-password))
  gives a new export key, so the old wrap key is gone. The user can then no
  longer read the user's own encrypted fields, unless the user kept a recovery
  code. The other users who share a row can still read it.
- Recovery codes: the client can make one random code, which it shows one
  time. The code also wraps the private encryption key. **Open:** should the
  client offer it by default?

## What this does not protect

- Metadata that the server needs: which rows exist, who owns them, who can
  read them through shares, their sizes, and when they change.
- A dishonest server can withhold, delete or replay old ciphertext. Signed
  writes ([Signed requests](requests.md)) and the audit log let you detect this.
  They do not make it impossible.
- A compromised client device sees the plaintext. So does client code that
  comes over an untrusted network ([Threat model](threat-model.md)).
