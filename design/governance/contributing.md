---
style: ste
summary: >
  The rules for every change, by people and by agents: how to start a task,
  the definition of done, how to change the design, the security rules for
  code, the code conventions, the tests and the book.
links: [introduction, goals, stack, roadmap, status, decisions, implementation, threat-model, deployment, layout, documentation, transport]
---

# Working on SRS

Status: **Implemented**. These rules apply to every change, by people and by
agents.

## Before starting

1. Read [Introduction](../vision/introduction.md), [Goals](../vision/goals.md)
   and [Stack](../architecture/stack.md).
2. Read this chapter.
3. Pick the first task in [Roadmap](../delivery/roadmap.md) whose state is
   **Next**.
4. Read every chapter that the task cites.
5. Read the known gaps in [Status and verification](../delivery/status.md)
   that touch the task.

Work on one task at a time. If the book does not settle a question that the
task needs answered, do not guess. Add the question to the open questions in
[Status and verification](../delivery/status.md), and ask the maintainer.

## Definition of done

A change is done when all of these conditions are true:

- The *done when* condition of the task in
  [Roadmap](../delivery/roadmap.md) is true.
- New behaviour has tests. Every security rule that the change touches has a
  test that tries to break it.
- These commands pass:

```sh
bun install --frozen-lockfile
bun run typecheck
bun run test        # generates migrations, then runs every test
bun run audit
bun run docs:check  # every export documented; the book matches the repository
bun run design      # the book compiles
```

- Somebody ran every command in the book or the README as written, in a
  fresh checkout. The output matches the text.
- The book is updated. The task is **Done**, the chapter status lines are
  correct, and [Status and verification](../delivery/status.md) lists new gaps.
- The requirements chapters and the TSDoc comments describe any changed
  user-visible behaviour.
- The commit message names the task, for example
  `v0.3.2: Noise NK handshake`.
- `package.json` has the version of the task, and the commit has a tag with it
  ([Roadmap](../delivery/roadmap.md)).

## Changing the design

- A rule in this book changes only with a new row in
  [Decision log](decisions.md), in the same change. Mark a replaced row
  **Superseded**, with the id of its replacement. Never delete a row.
- Never edit a frozen protocol version
  ([Implementation plan](../engineering/implementation.md)). A change to the
  wire format adds a new version string and its own fixtures.
- A change that touches the security part must say in the commit message
  which properties in [Threat model](../security/threat-model.md) it affects.
  It must add attack tests for them.
- Do not make security weaker to adopt a standard or a library
  ([Goals](../vision/goals.md)).

## Security rules for code

- Never implement a cryptographic primitive. Use the libraries in
  [Stack](../architecture/stack.md).
- Compare MACs, tokens and hashes in constant time.
- Never log secrets, tokens, request bodies or query strings.
- Never build SQL from user input. Identifiers come from the built schema, and
  `quote()` quotes them. Values are always bound parameters.
- Every failure of an authentication or protocol check returns the same
  response, so the response does not show the reason.
- Hidden rows return `404`, never `403`.

## Code conventions

The existing code sets the style. Match it.

- TypeScript, strict. No semicolons, single quotes, two-space indent.
- Functions are `const` arrow functions. Multi-line objects, arrays and
  argument lists use leading commas.
- Documentation flows in one direction. This book decides behaviour. The code
  documents itself with TSDoc comments, and TypeDoc generates the reference in
  `doc/` from them. Nobody writes the contents of `doc/` by hand.
- Every exported function, type and constant has a TSDoc comment: a summary,
  `@param`, `@returns`, `@throws` where relevant, and `@example` for public
  API. If not, `docs:check` fails.
- An internal function gets a TSDoc summary when its name does not make its
  purpose clear.
- A TSDoc comment says what the code does. It cites the book chapter for the
  reason. It does not repeat design rules.
- Imports use explicit `.ts` extensions.
- Errors returned to clients come from the `ApiError` factories in
  `src/server/errors.ts`.
- Settings are environment variables named `SRS_*`. One place reads them, and
  startup validates them. `.env.example` and
  [Deployment](../operations/deployment.md) list them.
- File names are kebab-case.

## Tests

- `spec/` holds end-to-end tests. They drive the app through
  `app.request(...)` with a migrated in-memory database (`spec/helpers/`).
- `spec/unit/` holds unit tests, in folders by module.
- Protocol behaviour also gets conformance fixtures: frozen JSON cases in
  `conformance/`. Check each case by hand before you commit it. A case changes
  only when the behaviour that it sets changes
  ([Implementation plan](../engineering/implementation.md)).
- Tests must not depend on network access or on the order in which they run.

## The book

[Developer documentation](documentation.md) gives the rules for the book.
These are the most important ones:

- Each chapter is one Markdown file at `design/<part>/<chapter>.md`.
- A chapter starts with frontmatter: `style`, `summary` and `links`.
- Add the path of a new chapter to `design/index.md`, after the last path of
  the same part.
- When a new chapter adds a type of file, add a row to
  [Repository layout](../engineering/layout.md).
- Refer to a chapter or section by a relative link to its file and heading,
  for example `[Transport](../security/transport.md)`. Never refer to a
  number.
- Every chapter starts with a status line
  ([Introduction](../vision/introduction.md)).
- Write in the style of the chapter ([Content style](../brand/content-style.md)).
- Describe the design as it is. Do not tell how it came to be.
- Build the book with `bun run design`. The PDFs in `dist/` are not committed.
