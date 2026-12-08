/**
 * The Rust server program (`crates/srs-server`) as a separate process: the
 * bearer transport, metrics, scheduled backups, `backup`, `restore`,
 * `migrate`, `verify-signatures`, `rotate-keys` and `import`. The HTTP suite covers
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
import { writeShopDatabase } from './fixtures/shop-db.ts'
import { writeTursoDatabase } from './fixtures/turso-db.ts'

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

  const importing =
    async (write: (file: string) => unknown) => {
      const at = await mkdtemp(join(tmpdir(), 'srs-rust-import-'))
      await write(join(at, 'source.db'))
      const before = Bun.hash(await Bun.file(join(at, 'source.db')).arrayBuffer())
      const planned = await run(['import', 'source.db', '--out', 'schemas'], at, {})
      expect(planned.code).toBe(0)
      const init = await run(['init', 'schemas'], at, {})
      expect(init.code).toBe(0)
      const pick = (name: string) => init.out.match(new RegExp(`${name}=(\\S+)`))![1]!
      const env = { OPAQUE_SERVER_SETUP: pick('OPAQUE_SERVER_SETUP'), SRS_SERVER_KEYS: pick('SRS_SERVER_KEYS') }
      const pin = init.out.match(/srs1:[a-z2-7]+/)![0]
      const first = await serve(at, env)
      try {
        const owner = createSecureClient({ baseUrl: first.url, serverKey: pin })
        await owner.register({ username: 'paul', password: 'a long password 3' })
      } finally {
        await stop(first.child)
      }
      const copied = await run(['import', 'source.db', '--data', '--owner', 'paul'], at, env)
      expect(copied.code).toBe(0)
      expect(Bun.hash(await Bun.file(join(at, 'source.db')).arrayBuffer())).toBe(before)
      const again = await run(['import', 'source.db', '--data', '--owner', 'paul'], at, env)
      expect(again.err).toContain('already has rows')
      return { at, env, pin, copied }
    }

  test('imports an SQLite database: schemas, then rows owned by one user', async () => {
    const { at, env, pin, copied } = await importing(writeShopDatabase)
    try {
      for (const line of ['customers: 2 rows', 'products: 2 rows', 'orders: 2 rows', 'order_items: 3 rows', 'user_imported: 1 rows'])
        expect(copied.out).toContain(line)
      const { child, url } = await serve(at, env)
      try {
        const paul = createSecureClient({ baseUrl: url, serverKey: pin })
        await paul.login({ username: 'paul', password: 'a long password 3' })
        const get = async (path: string) => (await paul.request(path, { method: 'GET', headers: { accept: 'application/vnd.api+json' } })).json() as never
        const customer = await get('/customers/7') as { data: { attributes: Record<string, unknown> } }
        expect(customer.data.attributes).toMatchObject({ name: 'Ada', email: 'ada@example.com', active: true, created_at: Date.UTC(2024, 4, 1, 10) })
        const order = await get('/orders/100?include=customers') as { data: { relationships: { customers: { data: unknown } } }, included: { id: string }[] }
        expect(order.data.relationships.customers.data).toEqual({ type: 'customers', id: '7' })
        expect(order.included.map(x => x.id)).toEqual(['7'])
        expect((await get('/order_items?filter[products.title]=Lamp') as { data: unknown[] }).data).toHaveLength(2)
      } finally {
        await stop(child)
      }
    } finally {
      await rm(at, { recursive: true, force: true })
    }
  })

  test('imports a Turso database: uuid keys keep their values and uuid foreign keys become relations', async () => {
    const { at, env, pin } = await importing(writeTursoDatabase)
    try {
      const { child, url } = await serve(at, env)
      try {
        const paul = createSecureClient({ baseUrl: url, serverKey: pin })
        await paul.login({ username: 'paul', password: 'a long password 3' })
        const get = async (path: string) => (await paul.request(path, { method: 'GET', headers: { accept: 'application/vnd.api+json' } })).json() as never
        const first = await get('/note/0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c01?include=tag') as
          { data: { attributes: Record<string, unknown>, relationships: { tag: { data: unknown } } }, included: { attributes: { name: string } }[] }
        expect(first.data.attributes).toMatchObject({ body: 'first', source: '0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9cff', links: [{ url: 'https://example.com', n: 1.5 }] })
        expect(first.data.relationships.tag.data).toEqual({ type: 'tag', id: '01a1963d-462a-7781-99a0-6245abad7928' })
        expect(first.included.map(x => x.attributes.name)).toEqual(['cisco'])
        const linux = await get('/note?filter[tag.name]=linux') as { data: { id: string }[] }
        expect(linux.data.map(x => x.id)).toEqual(['0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c02'])
      } finally {
        await stop(child)
      }
    } finally {
      await rm(at, { recursive: true, force: true })
    }
  })
})
