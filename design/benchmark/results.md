---
style: ste
summary: >
  Generated benchmark results that compare the TypeScript server, the hybrid
  server and the Rust program. This chapter is not a source of truth: it
  records one run on one machine.
links: [development, architecture]
---

# Benchmark results

Status: **Implemented**: `scripts/bench-chapter.ts` generates this chapter
from the output of `scripts/bench.ts`. Do not edit it by hand.

> **Not a source of truth.** This chapter is generated. It records one
> benchmark run on one machine. The numbers change with the hardware, the load
> and the code. No rule in this book depends on them. When this chapter and
> another chapter disagree, the other chapter is correct.

## What was measured

The benchmark compares three servers on the same project and the same seeded
database: one user and 200 notes. Each run starts the server on a new copy of
the database.

- **TypeScript**: the TypeScript server.
- **Hybrid**: the TypeScript server with every `SRS_IMPL_*` set to `rust`.
- **Rust**: the Rust program, `srs`.

Over the bearer transport, `oha` loads each server with 16 connections: the
health check, a list of 20, one note, and creates. The Noise rows time
requests one at a time through the secure client. p50 is the typical request.
p99 is the slowest request in 100. On Linux with two or more cores, the server
runs on core 0 and the load on core 1.

[Development](../engineering/development.md) tells you how to run the
benchmark.

## Results

Median of 3 runs, 10 s of load each, 2 cores.

Machine: Intel(R) Xeon(R) Processor, 2 cores, linux 6.18.44-fc-v1422, Bun 1.4.4, 2026-12-09.

### Throughput

![Requests per second for each server](figures/throughput-light.svg)

More is better. The bars are requests per second over the bearer transport,
with 16 connections. Compared with TypeScript, Rust answers 2.9 times as many
lists, 6.5 times as many single notes, and 2.7 times as many creates.

### Latency

![Typical and slow request times for each server](figures/latency-light.svg)

Shorter and further left is better. Each line goes from p50 (the filled dot)
to p99 (the ring). The labels give p50 / p99 in milliseconds. A short line
means that the server stays steady under load.

### Encrypted transport

![Typical and slow request times through the Noise transport](figures/noise-light.svg)

These are requests through the Noise transport, one at a time, through the
secure client. The time includes the encryption, the signature and the client.

### Memory

![Memory of each server when idle and after load](figures/memory-light.svg)

Less is better. The first group is the memory after startup. The second group
is the memory after all the load.

### Startup

![Startup time of each server](figures/startup-light.svg)

The time from the start of the process to the first answer of the health
check.

### All results

| Measure | TypeScript | Hybrid | Rust |
| --- | ---: | ---: | ---: |
| startup ms | 413 | 318 | 11 |
| memory idle MB | 96 | 96 | 30 |
| health check: per second | 68,417 | 69,420 | 61,556 |
| health check: p50 ms | 0.20 | 0.19 | 0.27 |
| health check: p99 ms | 0.79 | 0.73 | 0.46 |
| list of 20: per second | 1,195 | 2,197 | 3,495 |
| list of 20: p50 ms | 12.57 | 6.63 | 4.71 |
| list of 20: p99 ms | 26.73 | 16.70 | 7.16 |
| one note: per second | 2,068 | 5,660 | 13,438 |
| one note: p50 ms | 6.54 | 2.55 | 1.23 |
| one note: p99 ms | 18.57 | 6.56 | 1.74 |
| create: per second | 850 | 1,470 | 2,298 |
| create: p50 ms | 17.31 | 10.48 | 7.22 |
| create: p99 ms | 35.33 | 19.25 | 11.93 |
| memory after load MB | 446 | 111 | 32 |
| Noise create: p50 ms | 3.23 | 2.06 | 1.36 |
| Noise create: p99 ms | 8.31 | 5.98 | 3.02 |
| Noise list: p50 ms | 1.91 | 1.19 | 0.99 |
| Noise list: p99 ms | 5.62 | 3.99 | 2.08 |
| Noise one: p50 ms | 1.49 | 0.84 | 0.60 |
| Noise one: p99 ms | 4.60 | 3.28 | 1.68 |

## Generating this chapter

1. Run `bun run build:native`.
2. Run `bun run build:server`.
3. Run `bun run bench`.
4. Run `bun run bench:book`.
