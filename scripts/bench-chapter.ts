/**
 * Write the benchmark chapter of the design book from `bench-results.md`:
 *
 *   bun run bench:book
 *
 * `bun run bench` writes `bench-results.md`. This script turns it into
 * `design/benchmark/results.md`, with a notice that the chapter is generated
 * and is not a source of truth. Do not edit that chapter by hand.
 *
 * @module
 */
import { cpus, platform, release } from 'node:os'
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { join, resolve } from 'node:path'

const root = resolve(import.meta.dir, '..')

/** The machine a benchmark runs on, as one line: processor, cores, system, Bun and the date. */
export const machine = (): string => {
  const cpu = cpus()[0]?.model.trim() ?? 'unknown processor'
  return `Machine: ${cpu}, ${cpus().length} cores, ${platform()} ${release()}, Bun ${Bun.version}, ${new Date().toISOString().slice(0, 10)}.`
}

/** The chapter text for one `bench-results.md`. */
export const chapter = (results: string): string => {
  const lines = results.trim().split('\n')
  const setup = lines.find(l => l.startsWith('Median of')) ?? ''
  const where = lines.find(l => l.startsWith('Machine:')) ?? 'Machine: not recorded.'
  const table = lines.filter(l => l.startsWith('|')).join('\n')
    .replace('| Measure | ts | hybrid | rust |', '| Measure | TypeScript | Hybrid | Rust |')
  return `---
style: ste
summary: >
  Generated benchmark results that compare the TypeScript server, the hybrid
  server and the Rust program. This chapter is not a source of truth: it
  records one run on one machine.
links: [development, architecture]
---

# Benchmark results

Status: **Implemented**: \`scripts/bench-chapter.ts\` generates this chapter
from the output of \`scripts/bench.ts\`. Do not edit it by hand.

> **Not a source of truth.** This chapter is generated. It records one
> benchmark run on one machine. The numbers change with the hardware, the load
> and the code. No rule in this book depends on them. When this chapter and
> another chapter disagree, the other chapter is correct.

## What was measured

The benchmark compares three servers on the same project and the same seeded
database: one user and 200 notes. Each run starts the server on a new copy of
the database.

- **TypeScript**: the TypeScript server.
- **Hybrid**: the TypeScript server with every \`SRS_IMPL_*\` set to \`rust\`.
- **Rust**: the Rust program, \`srs\`.

Over the bearer transport, \`oha\` loads each server with 16 connections: the
health check, a list of 20, one note, and creates. The Noise rows time
requests one at a time through the secure client. p50 is the typical request.
p99 is the slowest request in 100. On Linux with two or more cores, the server
runs on core 0 and the load on core 1.

[Development](../engineering/development.md) tells you how to run the
benchmark.

## Results

${setup}

${where}

${table}

## Generating this chapter

1. Run \`bun run build:native\`.
2. Run \`bun run build:server\`.
3. Run \`bun run bench\`.
4. Run \`bun run bench:book\`.
`
}

if (import.meta.main) {
  const results = readFileSync(join(root, 'bench-results.md'), 'utf8')
  mkdirSync(join(root, 'design/benchmark'), { recursive: true })
  writeFileSync(join(root, 'design/benchmark/results.md'), chapter(results))
  console.log('Wrote design/benchmark/results.md')
}
