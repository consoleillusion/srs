# Working on SRS

The design book in `design/` is the source of truth for this project: goals,
stack, architecture, the security protocol, the roadmap, and the rules for
changes. The chapters are Markdown files; read them directly, you do not need
to build the PDF.

Start here, in order:

1. `design/vision/introduction.md` — what the book governs and how to read it.
2. `design/vision/goals.md` and `design/architecture/stack.md` — direction and required libraries.
3. `design/governance/contributing.md` — how to pick a task, conventions, security rules,
   and the definition of done.
4. `design/delivery/roadmap.md` — pick the first task marked **Next**.
5. The chapters that task cites, and `design/delivery/status.md` for known gaps.

`design/index.typ` is the only Typst source: it holds the brand and layout and
renders the Markdown chapters into `dist/srs.pdf`.

Every change must pass:

```sh
bun install --frozen-lockfile
bun run typecheck
bun run test
bun run audit
bun run docs:check
bun run design
```

A change to the Rust crates must also pass these, as CI runs them:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bun run build:server
SRS_CONFORMANCE_SERVER="$PWD/native/srs.linux-x64" bun test spec/conformance.test.ts -t 'conformance: http'
SRS_RUST_SERVER="$PWD/native/srs.linux-x64" bun test spec/rust-server.test.ts
(cd apps/sample && bun install && bun run typecheck && bun run check)
```

The TypeScript and Rust servers implement the same book: a behaviour changed
in one is changed in the other in the same change.

Protocol conformance fixtures in `conformance/` are frozen files: change one
only when the behaviour it pins changes.

When a task is done, update `design/delivery/roadmap.md` (state and status lines) in
the same change. Design rules change only with a new row in
`design/governance/decisions.md`. If the book does not settle a question, record it in
`design/delivery/status.md` under open questions and ask the maintainer instead of
guessing.
