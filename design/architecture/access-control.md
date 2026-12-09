---
style: ste
summary: >
  How SRS decides who can read and change each row: the `x-access` keys and
  their secure defaults, the rules for owners, shares, visibility, roles and
  inheritance, and the known limits.
links: [requests]
---

# Access control

Status: **Implemented**, with the meaning of `signed` under the Noise
transport ([Signed requests](../security/requests.md)). The files are
`src/server/scope.ts`, `src/db/access.ts` and `src/server/app/guard.ts`. The
Rust files are `crates/srs-query/src/scope.rs` and
`crates/srs-server/src/app.rs`. The tests are `conformance/access`,
`spec/access.test.ts`, `spec/sharing.test.ts`, `spec/visibility.test.ts`,
`spec/inherit.test.ts` and `spec/roles.test.ts`.

## Decision

Authorization is declarative and central. Each resource has an `x-access`
object. Every key is optional. When a key is absent, the secure default
applies.

| **Key** | **Default** | **Meaning** |
| --- | --- | --- |
| `read` | `session` | `public` lets requests without a session read rows whose visibility is `public`. |
| `create` | `session` | `public` allows anonymous creates; `role` limits creates to role holders; `none` means only the server creates rows. |
| `visibility` | all values | The visibilities an owner may choose. |
| `defaultVisibility` | `private` | The visibility a new row gets. |
| `shareable` | `false` | Derives a share table so owners can grant read or write to users and groups. |
| `signed` | `false` | Operations whose signatures are always retained, and which are refused without a signature ([Signed requests](../security/requests.md)). |
| `roles` | none | Role name to operations; holders may perform them on every row. |
| `inherit` | none | A to-one relation: whoever can read the parent can read this row. |
| `audited` | `false` | Operations recorded in `audit_log`. |

## Rules

- The owner is the creator. A client never sets the owner.
- An update needs ownership or a write share. A delete, a visibility change
  and share management need ownership.
- These callers can read a row:
  - its owner;
  - anyone, if the row is `public`;
  - any signed-in user, if the row is `authenticated`;
  - the holders of a read share, if the row is `shared`.
- Embedded related rows follow the same rule.
- A row that the caller cannot read returns `404`, never `403`. Thus the
  response does not show that the row exists.
- A forbidden operation on a readable row returns `403`. Such operations are:
  a change, a delete, or a link to the row from a row that the caller writes.
- Roles come from `user_role` rows and from the configured admin list. Only
  admins manage `user_role` rows. Groups never give roles.
- Inheritance applies to reads only, to a maximum of three levels.
- An audited write and its audit rows commit in one transaction.
- `audit_log` is append-only. The schema sets `x-append-only: true`, which
  generates triggers. The triggers make every `UPDATE` and `DELETE` on the
  table fail.

## Known limits

- The owner of a parent row cannot moderate child rows that the owner does not
  own.
