---
style: ste
summary: >
  What SRS is, and how to read this book: the book is the source of truth
  (except the generated benchmark part), the status markers, the writing
  conventions and the parts. Read it first.
links: [status, decisions, roadmap, contributing, documentation, why]
---

# Introduction

Status: **Implemented**: this book is maintained.

SRS (Standard Resource Server) turns a folder of JSON Schema files into a
backend. The backend has database tables, relations, views, migrations, a
JSON:API, user accounts and per-row access control. Application authors write schema, not
CRUD handlers. Anyone can run SRS with one command, also on internal networks
without TLS.

## This book is the source of truth

This book decides what SRS is, how SRS must behave, how we build it and what
we do next. The only exception is the benchmark part, which is generated and
is not a source of truth. Maintainers, contributors and AI agents all read it. It must be
complete enough that each of them can start the next task without other
context.

- When the code and this book disagree, the book gives the intended
  behaviour. The difference is a defect. List it under known gaps
  ([Status and verification](../delivery/status.md)) and fix it. The only
  alternative is to change the book first through the decision log
  ([Decision log](../governance/decisions.md)).
- Documentation flows in one direction. This book decides behaviour and holds
  the requirements. The code documents itself with TSDoc comments, and TypeDoc
  generates the API reference into `doc/` from them. Nobody writes the
  contents of `doc/` by hand.
- The roadmap ([Roadmap](../delivery/roadmap.md)) is the only list of planned
  work. Add work to the roadmap before you start it.
- [Working on SRS](../governance/contributing.md) tells you how to work on
  SRS. It gives the conventions and the checks that every change must pass.
- [Developer documentation](../governance/documentation.md) gives the rules
  for this book: the parts, the chapters, the frontmatter and the writing
  styles.

## Status markers

Every chapter starts with a status line:

- **Implemented**: the code follows this chapter.
- **Specified**: the design is settled, but the code does not follow it yet.
- **Open**: the design is not settled. Do not build it.

## Conventions

*Must*, *must not*, *should* and *may* have their usual specification
meanings. In a requirement, *shall* and *shall not* give the rule
([Content style](../brand/content-style.md)). Identifiers, settings and wire
values are in `monospace`. The sign `‖` joins byte strings. Lengths in byte
layouts are in bytes.

## How the book is organised

The book has ten parts. The order of the chapters is in `design/index.md`.

- **vision**: the problem that SRS solves and its uses ([Why SRS](why.md)),
  this introduction and the goals.
- **requirements**: the rules for the schema keywords, the data model, the
  API, the authentication routes, the browser console and SRS on a device.
- **architecture**: the stack, the architecture, the schema, migrations,
  views, existing databases, access control and the HTTP API.
- **security**: the threat model and the protocol: transport, accounts,
  signed requests, the account lifecycle and encryption.
- **engineering**: the repository layout, the development commands and the
  implementation plan.
- **delivery**: the roadmap, and the status with its known gaps.
- **operations**: operations and deployment.
- **brand**: the visual identity and the content style.
- **governance**: the contributor rules, the decision log and the rules for
  this book.
- **benchmark**: generated benchmark results. This part is **not a source of
  truth**. It records one run on one machine.

If you must decide whether to use SRS, read [Why SRS](why.md). If you are new
to the code, read the vision, engineering and governance parts first. Then
read the chapters that your task cites.
