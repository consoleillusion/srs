/**
 * Write the benchmark chapter of the design book from `bench-results.md`:
 *
 *   bun run bench:book
 *
 * `bun run bench` writes `bench-results.md`. This script turns it into
 * `design/benchmark/results.md` and its charts in `design/benchmark/figures/`,
 * with a notice that the chapter is generated and is not a source of truth.
 * Do not edit that chapter or its charts by hand.
 *
 * @module
 */
import { cpus, platform, release } from 'node:os'
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { charts, parseResults } from './bench-charts.ts'

const root = resolve(import.meta.dir, '..')

/** The machine a benchmark runs on, as one line: processor, cores, system, Bun and the date. */
export const machine = (): string => {
  const cpu = cpus()[0]?.model.trim() ?? 'unknown processor'
  return `Machine: ${cpu}, ${cpus().length} cores, ${platform()} ${release()}, Bun ${Bun.version}, ${new Date().toISOString().slice(0, 10)}.`
}

/** How many times one value is another, as "2.9 times". */
const times = (a: number, b: number) => `${(a / b).toFixed(1)} times`

/** A chart in the chapter: the light version, which the dark build swaps for its dark twin. */
const figure = (stem: string, alt: string) => `![${alt}](figures/${stem}-light.svg)`

/** The chapter text for one `bench-results.md`. */
export const chapter = (results: string): string => {
  const r = parseResults(results)
  const v = (label: string) => r.get(label) ?? [Number.NaN, Number.NaN, Number.NaN]
  const [list, one, create] = ['list of 20', 'one note', 'create'].map(k => v(`${k}: per second`)) as [number[], number[], number[]]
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

### Throughput

${figure('throughput', 'Requests per second for each server')}

More is better. The bars are requests per second over the bearer transport,
with 16 connections. Compared with TypeScript, Rust answers ${times(list[2]!, list[0]!)} as many
lists, ${times(one[2]!, one[0]!)} as many single notes, and ${times(create[2]!, create[0]!)} as many creates.

### Latency

${figure('latency', 'Typical and slow request times for each server')}

Shorter and further left is better. Each line goes from p50 (the filled dot)
to p99 (the ring). The labels give p50 / p99 in milliseconds. A short line
means that the server stays steady under load.

### Encrypted transport

${figure('noise', 'Typical and slow request times through the Noise transport')}

These are requests through the Noise transport, one at a time, through the
secure client. The time includes the encryption, the signature and the client.

### Memory

${figure('memory', 'Memory of each server when idle and after load')}

Less is better. The first group is the memory after startup. The second group
is the memory after all the load.

### Startup

${figure('startup', 'Startup time of each server')}

The time from the start of the process to the first answer of the health
check.

### All results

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
  const figures = join(root, 'design/benchmark/figures')
  mkdirSync(figures, { recursive: true })
  const all = charts(parseResults(results))
  for (const mode of ['light', 'dark'] as const)
    for (const [stem, svg] of Object.entries(all[mode])) writeFileSync(join(figures, `${stem}-${mode}.svg`), svg)
  console.log('Wrote design/benchmark/results.md and its charts')
}
