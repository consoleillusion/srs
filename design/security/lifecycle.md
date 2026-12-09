---
style: ste
summary: >
  The account lifecycle routes and what they do: logout, devices, password
  change, revocation of an identity key, a forgotten password, server key
  rotation, and why SRS never deletes accounts.
links: [schema]
---

# Account lifecycle

Status: **Implemented** for the Noise transport in
`src/auth/channel-lifecycle.ts`. Key rotation is in
`src/protocol/server-keys.ts` and `srs rotate-keys`. The Rust files are
`crates/srs-server/src/accounts.rs` and `crates/srs-server/src/commands.rs`.

Each operation in this chapter is a signed request in a logged-in channel,
unless the chapter says otherwise. `audit_log` records each operation with the
resource `account`.

| **Route** | **Effect** |
| --- | --- |
| `DELETE /account/login/current` | Log out: end this login and its channels. |
| `GET /account/logins` | List active logins: `id`, `createdAt`, `expiresAt`, `current`. |
| `DELETE /account/logins/:id` | End one login. |
| `DELETE /account/logins?others=true` | End every login but this one. |
| `POST /account/password`, `PUT /account/password/:id` | Change the password (two OPAQUE steps). |
| `POST /account/identity/revoke` | Revoke one's own identity key. |
| `POST /account/rekey`, `PUT /account/rekey/:id` | After revocation: new password and new identity key. Allowed only right after a login that found no usable identity key. |
| `POST /account/resets` | Admin: issue a reset token for `userId`. |
| `POST /account/reset`, `PUT /account/reset/:id` | Redeem a reset token (no login needed): new password and new identity key. |
| `POST /account/users/:id/disable`, `…/enable`, `…/revoke` | Admin: disable or enable a user, or revoke their identity key. |

## Logout

1. The client sends `DELETE /account/login/current`.
2. The server marks the login record as ended.
3. The server drops every channel that uses the login.
4. The client discards its session key, identity key and login id.

The server refuses a certificate that names an ended login. Thus a device
whose login ended cannot resume.

## Devices

`GET /account/logins` lists the user's logins that have not ended.
`DELETE /account/logins/:id` ends one login and drops its channels.
`DELETE /account/logins?others=true` ends every other login.

## Password change

1. Inside the channel, the client runs OPAQUE registration again.
2. The client gets a new registration record and a new export key.
3. The client wraps the *same* identity key under the new wrap key.
4. The client sends the new record and the new wrapped key, with a signature.
5. The server replaces both in one transaction.
6. The server ends every other login, unless the client asks it not to.

The identity key does not change, so every earlier signature stays valid.

## Revocation

A user who believes that someone knows the identity key or the password
revokes the identity key. The current session signs the revocation, or an
admin does it.

- The identity key row gets a `revoked_at` time.
- Every login that the key certified ends. The server refuses new certificates
  from the key.
- Signatures from before `revoked_at` stay verifiable. Verification reports
  them as *made before revocation*. The server refuses signatures after it.

The user then makes a new identity key:

1. The user logs in with OPAQUE.
2. The login answers `rekeyRequired: true` and no identity key.
3. The client runs a new OPAQUE registration with a new password.
4. The client generates a new identity key.
5. The client wraps the new key under the new export key.
6. The client registers the key with a proof of possession (`/account/rekey`).
7. The client certifies a session with the new key, as usual.

The login at step 1 still works, because the password did not change. Until
step 6, the channel stays unauthenticated, and it can only re-key.

An attacker who also knows the password can race the user to this step. An
admin reset ([Forgotten password](lifecycle.md#forgotten-password)) settles
the race.

## Forgotten password

OPAQUE cannot recover a password. Without the password, nobody can unlock the
identity key. Thus recovery creates a new identity key:

1. An admin issues a reset token for the user.
2. The admin gives the token to the user out of band.
3. In a channel, the user sends the token and a new OPAQUE registration.
4. The user also sends a new wrapped identity key and its proof of possession.
5. The server consumes the token and replaces the OPAQUE record.
6. The server marks the old identity key as *retired*, not revoked.
7. The server registers the new identity key.
8. All logins end.

The token is 32 random bytes for one use, valid for one hour. The server
stores only its hash.

Signatures from the retired key stay valid. An admin who issues a reset can
then sign in as the user. Nothing can prevent this while recovery exists.
These measures reduce the risk:

- The audit log records every reset.
- The login answer carries `lastReset`, so the user sees the reset at the next
  login.
- Verifiers hold the reset, and also the user, accountable for signatures
  after an admin reset.

A deployment that needs stronger guarantees can disable admin resets with
`SRS_ALLOW_RESET=false`. Then a forgotten password means a new account.

## Server key rotation

1. The operator runs `srs rotate-keys [--days 30]`.
2. The command creates a new key bundle and a *transition statement*.
3. The operator sets the three settings that the command prints.
4. The operator restarts the server.
5. After the stop date, the operator removes the two extra settings.

The old signing key signs the transition statement:

```text
"srs-rotate-v1" ‖ old_fingerprint_digest (32) ‖ new_x25519 (32)
‖ new_ed25519 (32) ‖ stop_at (8, milliseconds, big-endian)
```

The three settings are the new `SRS_SERVER_KEYS`, the old bundle as
`SRS_PREVIOUS_SERVER_KEYS`, and `SRS_KEY_TRANSITION` (the stop time and the
signature). The server checks the statement at startup. It does not start
with a statement that does not verify.

Until the stop date, these rules apply:

- `GET /noise/keys` returns the new bundle, with the old one as `previous` and
  the statement as `transition`.
- The handshake accepts either key.
- A client pinned to the old fingerprint verifies the statement with the old
  signing key. It then uses the new keys.
- The client reports the new fingerprint through `onServerKeyChange`, so the
  application can store it.

After the stop date, the server answers handshakes only with the new key. It
no longer offers the statement.

If a thief has the server key, nobody can trust a transition statement,
because the thief can sign one. Then give the clients the new fingerprint out
of band.

## Accounts are not deleted

Nobody can delete a user that owns keys ([Schema](../architecture/schema.md)).
Thus retained signatures stay attributable. An admin can *disable* a user:

- Every login ends.
- The server refuses logins with the same `401` as for a wrong password.

When the admin enables the user again, logins work again. An admin can clear
personal data columns. The user id, the identity key history and the
certificates stay.
