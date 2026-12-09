/**
 * Benchmark the servers on one project and one set of data:
 *
 *   bun run bench [--runs 3] [--seconds 10] [--only ts,hybrid,rust]
 *
 * `ts` is the TypeScript server, `hybrid` the TypeScript server with every
 * `SRS_IMPL_*` set to `rust` (needs `bun run build:native`), and `rust` the
 * Rust program (needs `bun run build:server`). Each run starts the server on a
 * fresh copy of the same seeded database (one user, 200 notes). Over the
 * bearer transport, `oha` (https://github.com/hatoo/oha, `cargo install oha`)
 * loads it for `--seconds` with 16 connections: the health check, a list of
 * 20, one note, and creating notes. Over the Noise transport, the TypeScript
 * secure client times requests one at a time. On Linux with two or more
 * cores, the server runs on core 0 and the load on core 1, so they do not
 * compete. Prints the median of the runs.
 */
import { machine } from './bench-chapter.ts'
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, cpSync } from 'node:fs'
import { availableParallelism, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { createResourceServerClient, createSecureClient } from '../src/client/index.ts'
import { nativePath } from '../src/native/index.ts'

const root = resolve(import.meta.dir, '..')
const { values } =
  parseArgs({ options: { runs: { type: 'string', default: '3' }, seconds: { type: 'string', default: '10' }, only: { type: 'string', default: 'ts,hybrid,rust' } } })
const runs = Number(values.runs)
const seconds = Number(values.seconds)
const program = join(root, 'native', `srs.${process.platform}-${process.arch}${process.platform === 'win32' ? '.exe' : ''}`)
const oha = Bun.which('oha') ?? join(process.env.HOME ?? '', '.cargo', 'bin', 'oha')
if (!existsSync(oha)) throw new Error('oha is not installed: cargo install oha')
const pin = (core: number) => process.platform === 'linux' && availableParallelism() > 1 && Bun.which('taskset') ? ['taskset', '-c', String(core)] : []

const kinds = values.only!.split(',').filter(kind => {
  if (kind === 'rust' && !existsSync(program)) { console.error(`Skipping rust: run bun run build:server first.`); return false }
  if (kind === 'hybrid' && !existsSync(nativePath())) { console.error(`Skipping hybrid: run bun run build:native first.`); return false }
  return true
})

const dir = mkdtempSync(join(tmpdir(), 'srs-bench-'))
const project = join(dir, 'project')
cpSync(join(root, 'templates/owned-notes'), join(project, 'schemas'), { recursive: true })
const init = Bun.spawnSync(['bun', join(root, 'src/cli.ts'), 'init', 'schemas'], { cwd: project, env: { PATH: process.env.PATH ?? '' } })
const out = init.stdout.toString()
const pick = (name: string) => out.match(new RegExp(`${name}=(\\S+)`))![1]!
const keys = { OPAQUE_SERVER_SETUP: pick('OPAQUE_SERVER_SETUP'), SRS_SERVER_KEYS: pick('SRS_SERVER_KEYS') }
const fingerprint = out.match(/srs1:[a-z2-7]+/)![0]

const settings = (kind: string, transport: string, db: string) => (
  { PATH: process.env.PATH ?? '', ...keys, SRS_TRANSPORT: transport, DB_PATH: db, SRS_LOG: 'false', SRS_RATE_LIMIT_PER_MINUTE: '0'
  , ...(kind === 'hybrid' ? { SRS_IMPL_PROTOCOL: 'rust', SRS_IMPL_SCHEMA: 'rust', SRS_IMPL_QUERY: 'rust', SRS_IMPL_ACCESS: 'rust', SRS_IMPL_STORE: 'rust' } : {}) })

const start =
  async (kind: string, transport: string, db: string, port: number) => {
    const command = kind === 'rust' ? [program, 'serve', '--port', String(port)] : ['bun', join(root, 'src/cli.ts'), 'serve', '--port', String(port)]
    const started = performance.now()
    const child = Bun.spawn([...pin(0), ...command], { cwd: project, env: settings(kind, transport, db), stdout: 'ignore', stderr: 'pipe' })
    for (;;) {
      if (await fetch(`http://127.0.0.1:${port}/healthz`).then(r => r.ok, () => false)) break
      if (performance.now() - started > 20_000) throw new Error(`${kind} did not start: ${await new Response(child.stderr).text()}`)
      await Bun.sleep(5)
    }
    return { child, startup: performance.now() - started, url: `http://127.0.0.1:${port}` }
  }
const rss = (pid: number) => {
  try { return Number(/VmRSS:\s+(\d+)/.exec(readFileSync(`/proc/${pid}/status`, 'utf8'))![1]) / 1024 } catch { return NaN }
}
const stop = async (child: ReturnType<typeof Bun.spawn>) => { child.kill('SIGTERM'); await child.exited }

// The seed: one database every run copies.
const seed = join(dir, 'seed.db')
const seeding = await start('ts', 'bearer', seed, 5890)
const owner = createResourceServerClient({ baseUrl: seeding.url, storage: null })
await owner.register({ username: 'bench', password: 'a long bench password' })
let noteId = ''
for (let i = 0; i < 200; i++)
  noteId = (await owner.post<{ data: { id: string } }>('/note', { data: { type: 'note', attributes: { title: `note ${i}`, body: 'x'.repeat(200) } } })).data.id
const session = owner.session!.sessionId
await stop(seeding.child)
const fresh = (name: string) => {
  const file = join(dir, name)
  for (const suffix of ['', '-wal']) {
    rmSync(file + suffix, { force: true })
    if (existsSync(seed + suffix)) copyFileSync(seed + suffix, file + suffix)
  }
  return file
}

type Row = Record<string, number>
const load =
  async (url: string, args: string[]) => {
    const run = Bun.spawnSync([...pin(1), oha, '-z', `${seconds}s`, '-c', '16', '--no-tui', '--output-format', 'json', ...args, url])
    const result = JSON.parse(run.stdout.toString())
    return { rps: result.summary.requestsPerSec, p50: result.latencyPercentiles.p50 * 1000, p99: result.latencyPercentiles.p99 * 1000 }
  }
const noise =
  async (url: string) => {
    const client = createSecureClient({ baseUrl: url, serverKey: fingerprint })
    const name = `noise${Date.now()}`
    await client.register({ username: name, password: 'a long bench password' })
    if (!client.isSignedIn) await client.login({ username: name, password: 'a long bench password' })
    const accept = { accept: 'application/vnd.api+json' }
    const json = { ...accept, 'content-type': 'application/vnd.api+json' }
    const time = async (n: number, request: (i: number) => Promise<unknown>) => {
      for (let i = 0; i < 20; i++) await request(i)
      const each: number[] = []
      for (let i = 0; i < n; i++) { const t = performance.now(); await request(i); each.push(performance.now() - t) }
      each.sort((a, b) => a - b)
      return { p50: each[Math.floor(n / 2)]!, p99: each[Math.floor(n * 0.99)]! }
    }
    let made = ''
    const create = await time(200, async i => {
      made = ((await client.request('/note', { method: 'POST', headers: json, body: JSON.stringify({ data: { type: 'note', attributes: { title: `n${i}` } } }) })).json() as { data: { id: string } }).data.id
    })
    const list = await time(300, () => client.request('/note?page[size]=20', { method: 'GET', headers: accept }))
    const one = await time(300, () => client.request(`/note/${made}`, { method: 'GET', headers: accept }))
    return { create, list, one }
  }

const results = new Map<string, Row[]>()
for (let run = 0; run < runs; run++)
  for (const kind of kinds) {
    const row: Row = {}
    const bearer = await start(kind, 'bearer', fresh(`${kind}.db`), 5891)
    row['startup ms'] = bearer.startup
    row['memory idle MB'] = rss(bearer.child.pid)
    const auth = ['-H', `authorization: Bearer ${session}`, '-H', 'accept: application/vnd.api+json']
    for (const [label, url, args] of
      [ ['health check', `${bearer.url}/healthz`, []]
      , ['list of 20', `${bearer.url}/note?page%5Bsize%5D=20`, auth]
      , ['one note', `${bearer.url}/note/${noteId}`, auth]
      , ['create', `${bearer.url}/note`, [...auth, '-m', 'POST', '-H', 'content-type: application/vnd.api+json', '-d', '{"data":{"type":"note","attributes":{"title":"bench","body":"created under load"}}}']]
      ] as [string, string, string[]][]) {
      const measured = await load(url, args)
      row[`${label}: per second`] = measured.rps
      row[`${label}: p50 ms`] = measured.p50
      row[`${label}: p99 ms`] = measured.p99
    }
    row['memory after load MB'] = rss(bearer.child.pid)
    await stop(bearer.child)
    const channel = await start(kind, 'noise', fresh(`${kind}.db`), 5892)
    const timed = await noise(channel.url)
    await stop(channel.child)
    for (const [label, value] of Object.entries(timed)) {
      row[`Noise ${label}: p50 ms`] = value.p50
      row[`Noise ${label}: p99 ms`] = value.p99
    }
    results.set(kind, [...results.get(kind) ?? [], row])
    console.error(`run ${run + 1}: ${kind} done`)
  }
rmSync(dir, { recursive: true, force: true })

const median = (xs: number[]) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)]!
const labels = Object.keys(results.get(kinds[0]!)![0]!)
const table = ['| Measure | ' + kinds.join(' | ') + ' |', '| --- |' + kinds.map(() => ' ---: |').join('')]
for (const label of labels) {
  const cells = kinds.map(kind => median(results.get(kind)!.map(x => x[label]!)))
  table.push(`| ${label} | ${cells.map(x => label.includes('per second') || label.includes('MB') || label.includes('startup') ? Math.round(x).toLocaleString('en') : x.toFixed(2)).join(' | ')} |`)
}
const report = table.join('\n')
console.log(report)
writeFileSync(join(root, 'bench-results.md'), `Median of ${runs} runs, ${seconds} s of load each, ${availableParallelism()} cores.\n\n${machine()}\n\n${report}\n`)
