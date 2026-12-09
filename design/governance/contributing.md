---
style: ste
summary: >
  1. Read [Introduction](../vision/introduction.md), [Goals](../vision/goals.md) and [Stack](../architecture/stack.md), then this chapter. 1. Pick the first task in [Roadmap](../delivery/roadmap.md) whose state is **Next**. Work on one task at a time. 1. Read every chapter the task cites, and [Status and verification](../delivery/status.md) for known gaps that touch it. 1. If the book does not settle a question the task…
links: [introduction, goals, stack, roadmap, status, decisions, implementation, threat-model, deployment, layout, transport]
---

# Working on SRS

Status: **Implemented** — these rules apply to every change, by people and by
agents.

## Before starting

1. Read [Introduction](../vision/introduction.md), [Goals](../vision/goals.md) and [Stack](../architecture/stack.md), then this chapter.
1. Pick the first task in [Roadmap](../delivery/roadmap.md) whose state is **Next**. Work on one task at a
  time.
1. Read every chapter the task cites, and [Status and verification](../delivery/status.md) for known gaps that touch it.
1. If the book does not settle a question the task needs answered, do not
  guess. Add it to the open questions in [Status and verification](../delivery/status.md) and ask the maintainer.

## Definition of done

A change is done when all of these hold:

- the task's *done when* condition in [Roadmap](../delivery/roadmap.md) holds;
- new behaviour has tests, and every security rule it touches has a test that
  tries to break it;
- these commands pass:

```sh
bun install --frozen-lockfile
bun run typecheck
bun run test        # generates migrations, then runs every test
bun run audit
bun run docs:check  # every export documented; the book matches the repository
bun run design      # the book compiles
```

- every command shown in the book or the README has been run as written, in
  a fresh checkout, and its output matches what the text says;
- the book is updated: the task set to **Done**, chapter status lines corrected,
  new gaps listed in [Status and verification](../delivery/status.md);
- the reference chapters (Part VI) and TSDoc comments describe any changed
  user-visible behaviour;
- the commit message names the task, for example `v0.3.2: Noise NK handshake`;
- `package.json` carries the task's version and the commit is tagged with it
  ([Roadmap](../delivery/roadmap.md)).

## Changing the design

- A rule in this book changes only with a new row in [Decision log](decisions.md), added in the
  same change. A replaced row is marked **Superseded** with the id of its
  replacement; rows are never deleted.
- A frozen protocol version ([Implementation plan](../engineering/implementation.md)) is never edited. A change to the
  wire format introduces a new version string and its own fixtures.
- A change that touches Part III must say, in the commit message, which
  properties in [Threat model](../security/threat-model.md) it affects, and add attack tests for them.
- Security must not be weakened to adopt a standard or a library ([Goals](../vision/goals.md)).

## Security rules for code

- Never implement a cryptographic primitive. Use the libraries in [Stack](../architecture/stack.md).
- Compare MACs, tokens and hashes in constant time.
- Never log secrets, tokens, request bodies, or query strings.
- Never build SQL from user input. Identifiers come from the built schema and
  are quoted with `quote()`; values are always bound parameters.
- Every failure of an authentication or protocol check returns the same
  response, so the reason is not revealed.
- Hidden rows return `404`, never `403`.

## Code conventions

The existing code sets the style; match it.

- TypeScript, strict; no semicolons; single quotes; two-space indent.
- Functions are `const` arrow functions. Multi-line objects, arrays and
  argument lists use leading commas.
- Documentation flows one way: this book decides behaviour, code documents
  itself with TSDoc comments, and TypeDoc generates the reference in `doc/`
  from them. Nothing in `doc/` is written by hand.
- Every exported function, type and constant has a TSDoc comment (summary,
  `@param`, `@returns`, `@throws` where relevant, `@example` for public API);
  `docs:check` fails otherwise. Internal functions get a TSDoc summary when
  their purpose is not obvious from the name.
- A TSDoc comment says what the code does and cites the book chapter for why,
  rather than restating design rules.
- Imports use explicit `.ts` extensions.
- Errors returned to clients are created with the `ApiError` factories in
  `src/server/errors.ts`.
- Settings are environment variables named `SRS_*`, read in one place, validated
  at startup, and listed in `.env.example` and [Deployment](../operations/deployment.md).
- File names are kebab-case.

## Tests

- `spec/` holds end-to-end tests that drive the app through
  `app.request(...)` with a migrated in-memory database (`spec/helpers/`).
- `spec/unit/` holds unit tests, organised by module.
- Protocol behaviour also gets conformance fixtures: frozen JSON cases in
  `conformance/`, checked by hand before they are committed and changed only
  when the behaviour they pin changes ([Implementation plan](../engineering/implementation.md)).
- Tests must not depend on network access or on the order they run in.

## The book

- One chapter per Markdown file in `design/`, rendered by `index.typ` under its
  part. A new chapter gets a `<name>.md` file, a raw Typst label after its
  heading (`<!--raw-typst <name> -->`), a `chapter("<name>")` line in
  `index.typ`, and a row in [Repository layout](../engineering/layout.md).
- Refer to chapters and sections by label (`[Transport](../security/transport.md)`), never by
  number.
- Every chapter starts with a status line ([Introduction](../vision/introduction.md)).
- Describe the design as it is; do not narrate how it came to be.
- Build with `bun run design`; the PDF at `dist/srs.pdf` is not committed.
