/**
 * The Rust server program (`crates/srs-server`) as a separate process: the
 * bearer transport, metrics, scheduled backups, `backup`, `restore`,
 * `migrate`, `verify-signatures` and `rotate-keys`. The HTTP suite covers
 * the Noise transport (`spec/conformance.test.ts` with
 * `SRS_CONFORMANCE_SERVER`). Runs when `SRS_RUST_SERVER` names the program,
 * as in CI after `bun run build:server`; skips otherwise.
 */
import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { existsSync, readdirSync } from 'node:fs'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createResourceServerClient, createSecureClient } from '../src/client/index.ts'

const program = process.env.SRS_RUST_SERVER
const run =
  async (args: string[], cwd: string, env: Record<string, string>) => {
    const child = Bun.spawn([program!, ...args], { cwd, env: { PATH: process.env.PATH ?? '', ...env }, stdout: 'pipe', stderr: 'pipe' })
    const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited])
    return { out, err, code }
  }
const freePort = () => 20_000 + Math.floor(Math.random() * 20_000)
const serve =
  async (cwd: string, env: Record<string, string>) => {
    const port = freePort()
    const child = Bun.spawn([program!, 'serve', '--port', String(port)], { cwd, env: { PATH: process.env.PATH ?? '', SRS_LOG: 'false', ...env }, stdout: 'pipe', stderr: 'pipe' })
    for (let i = 0; i < 100; i++) {
      if (await fetch(`http://127.0.0.1:${port}/healthz`).then(r => r.ok, () => false)) return { child, url: `http://127.0.0.1:${port}` }
      await Bun.sleep(50)
    }
    child.kill()
    throw new Error(`the server did not start:\n${await new Response(child.stderr).text()}`)
  }
const stop =
  async (child: ReturnType<typeof Bun.spawn>) => {
    child.kill('SIGTERM')
    expect(await child.exited).toBe(0)
  }

const SCHEMA = `title: Note
type: object
additionalProperties: false
x-access:
  signed: [create]
properties:
  title:
    type: string
    minLength: 1
required: [title]
`

describe.skipIf(!program)('Rust server program', () => {
  let dir = ''
  let keys: Record<string, string> = {}
  let fingerprint = ''

  beforeAll(async () => {
    dir = await mkdtemp(join(tmpdir(), 'srs-rust-'))
    await mkdir(join(dir, 'schemas'))
    await writeFile(join(dir, 'schemas', 'note.yaml'), SCHEMA)
    const init = await run(['init', 'schemas'], dir, {})
    expect(init.code).toBe(0)
    const pick = (name: string) => init.out.match(new RegExp(`${name}=(\\S+)`))![1]!
    keys = { OPAQUE_SERVER_SETUP: pick('OPAQUE_SERVER_SETUP'), SRS_SERVER_KEYS: pick('SRS_SERVER_KEYS') }
    fingerprint = init.out.match(/srs1:[a-z2-7]+/)![0]
  })
  afterAll(async () => { await rm(dir, { recursive: true, force: true }) })

  test('serves the bearer transport with signed requests', async () => {
    const { child, url } = await serve(dir, { ...keys, SRS_TRANSPORT: 'bearer', DB_PATH: 'bearer.db' })
    try {
      const client = createResourceServerClient({ baseUrl: url, storage: null })
      await client.register({ username: 'bob', password: 'a long password 2' })
      const made = await client.post<{ data: { id: string } }>('/note', { data: { type: 'note', attributes: { title: 'signed' } } }, { signed: true })
      const unsigned =
        await client.request('/note', { method: 'POST', headers: { 'content-type': 'application/vnd.api+json' }, body: JSON.stringify({ data: { type: 'note', attributes: { title: 'x' } } }) })
      expect(unsigned.status).toBe(401)
      const list = await client.get<{ data: { id: string }[] }>('/note')
      expect(list.data.map(x => x.id)).toEqual([made.data.id])
      await client.logout()
      const other = createResourceServerClient({ baseUrl: url, storage: null })
      expect(await other.login({ username: 'bob', password: 'not the password' }).then(() => 0, (e: { status: number }) => e.status)).toBe(401)
    } finally {
      await stop(child)
    }
  })

  test('keeps metrics, takes backups, and its signatures verify offline', async () => {
    const metricsPort = freePort()
    const { child, url } =
      await serve(dir, { ...keys, SRS_METRICS_PORT: String(metricsPort), SRS_BACKUP_DIR: 'backups', SRS_RETAIN_READS: 'true' })
    try {
      const client = createSecureClient({ baseUrl: url, serverKey: fingerprint })
      await client.register({ username: 'alice', password: 'a long password 1' })
      if (!client.isSignedIn) await client.login({ username: 'alice', password: 'a long password 1' })
      const headers = { accept: 'application/vnd.api+json', 'content-type': 'application/vnd.api+json' }
      expect((await client.request('/note', { method: 'POST', headers, body: JSON.stringify({ data: { type: 'note', attributes: { title: 'first' } } }) })).status).toBe(201)
      const metrics = await (await fetch(`http://127.0.0.1:${metricsPort}/metrics`)).text()
      expect(metrics).toContain('srs_http_requests_total{method="POST",route="/:type",status="201"} 1')
      expect(metrics).toContain('srs_logins_total{outcome="success"} 1')
      expect(metrics).toContain('srs_backup_age_seconds')
      expect(readdirSync(join(dir, 'backups')).filter(x => x.startsWith('srs-'))).toHaveLength(1)
    } finally {
      await stop(child)
    }
    const verified = await run(['verify-signatures'], dir, keys)
    expect(verified.code).toBe(0)
    expect(verified.out).toContain('1 retained signatures, 0 invalid.')
  })

  test('backs up, restores and migrates', async () => {
    expect((await run(['backup', 'copy.db'], dir, {})).code).toBe(0)
    const again = await run(['backup', 'copy.db'], dir, {})
    expect(again.code).toBe(1)
    expect(again.err).toContain('backups never overwrite a file')
    expect((await run(['restore', 'copy.db'], dir, {})).err).toContain('pass --force to replace it')
    expect((await run(['restore', 'copy.db', '--force'], dir, {})).code).toBe(0)
    expect((await run(['migrate'], dir, {})).out).toContain('Migrations applied')
  })

  test('rotates keys so pinned clients follow', async () => {
    const rotated = await run(['rotate-keys', '--days', '2'], dir, keys)
    expect(rotated.code).toBe(0)
    const pick = (name: string) => rotated.out.match(new RegExp(`  ${name}=(\\S+)`))![1]!
    const env =
      { OPAQUE_SERVER_SETUP: keys.OPAQUE_SERVER_SETUP!, SRS_SERVER_KEYS: pick('SRS_SERVER_KEYS')
      , SRS_PREVIOUS_SERVER_KEYS: pick('SRS_PREVIOUS_SERVER_KEYS'), SRS_KEY_TRANSITION: pick('SRS_KEY_TRANSITION') }
    const { child, url } = await serve(dir, env)
    try {
      const client = createSecureClient({ baseUrl: url, serverKey: fingerprint })
      await client.login({ username: 'alice', password: 'a long password 1' })
      const list = await client.request('/note', { method: 'GET', headers: { accept: 'application/vnd.api+json' } })
      expect(list.status).toBe(200)
      expect((list.json() as { data: unknown[] }).data).toHaveLength(1)
    } finally {
      await stop(child)
    }
    expect(existsSync(join(dir, '.db'))).toBe(true)
  })
})
