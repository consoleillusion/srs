/**
 * The Rust server program (`crates/srs-server`) as a separate process: the
 * bearer transport, metrics, scheduled backups, `backup`, `restore`,
 * `migrate`, `verify-signatures`, `rotate-keys`, `import`, `publish` and
 * `console`, the last in headless Chrome when one is installed. The HTTP suite covers
 * the Noise transport (`spec/conformance.test.ts` with
 * `SRS_CONFORMANCE_SERVER`). Runs when `SRS_RUST_SERVER` names the program,
 * as in CI after `bun run build:server`; skips otherwise.
 */
import { afterAll, beforeAll, describe, expect, setDefaultTimeout, test } from 'bun:test'
import { existsSync, readdirSync } from 'node:fs'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createResourceServerClient, createSecureClient, memoryStorage } from '../src/client/index.ts'
import { loadSchemas } from '../src/db/load-schemas.ts'
import { openDatabase } from '../src/db/open.ts'
import { createServerApp } from '../src/server/start.ts'
import { chromium } from 'playwright-core'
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
const chrome =
  [process.env.CHROME_PATH, '/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser']
    .find(x => x && existsSync(x))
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
  // Each case starts processes, and publish stretches passwords with Argon2.
  setDefaultTimeout(60_000)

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

  /** A project for publish from the publish fixtures, and an empty fake Turso account. */
  const publishing =
    async () => {
      const at = await mkdtemp(join(tmpdir(), 'srs-rust-publish-'))
      await mkdir(join(at, 'schemas'))
      for (const name of ['note.yaml', 'tag.yaml'])
        await Bun.write(join(at, 'schemas', name), Bun.file(join(import.meta.dir, 'fixtures/publish/schemas', name)))
      const init = await run(['init', 'schemas'], at, {})
      expect(init.code).toBe(0)
      const setup = init.out.match(/OPAQUE_SERVER_SETUP=(\S+)/)![1]!
      await mkdir(join(at, 'turso'))
      const env =
        { OPAQUE_SERVER_SETUP: setup, SRS_OWNER_PASSWORD: 'a long owner password'
        , SRS_TURSO_CLI: `bun ${join(import.meta.dir, 'helpers/fake-turso.ts')}`, FAKE_TURSO_STATE: join(at, 'turso') }
      return { at, env }
    }

  /** Log in on a database file through the TypeScript server and client, as the deployed site would. */
  const logInOn =
    async (file: string, schemas: string, setup: string) => {
      const saved = process.env.OPAQUE_SERVER_SETUP
      process.env.OPAQUE_SERVER_SETUP = setup
      const db = await openDatabase(file)
      const app = await createServerApp({ loaded: await loadSchemas({ schemaDir: [schemas] }), db, transport: 'bearer' })
      process.env.OPAQUE_SERVER_SETUP = saved
      const client = createResourceServerClient({ baseUrl: 'http://site', storage: memoryStorage(), fetch: async (input, init) => await app.fetch(input instanceof Request ? new Request(input, init) : new Request(input.toString(), init)) })
      await client.login({ username: 'paul', password: 'a long owner password' })
      return { client, close: async () => { await (db as unknown as { close: () => Promise<void> }).close?.() } }
    }

  test('publishes documents, retrying a failed upload, and the owner logs in on the result with the TypeScript client', async () => {
    const { at, env } = await publishing()
    try {
      const documents = join(import.meta.dir, 'fixtures/publish/documents')
      const result = await run(['publish', 'site-test', '--owner', 'paul', '--data', documents], at, { ...env, FAKE_TURSO_FAIL_IMPORTS: '1', SRS_PUBLISH_WAIT_SECONDS: '0' })
      expect(result.err).toBe('')
      expect(result.code).toBe(0)
      expect(result.out).toContain('2 tag, 2 note, owned by paul')
      expect(result.out).toContain('(attempt 2)')
      expect(result.out).toContain('SRS_DATABASE_URL=libsql://site-test-test.turso.io')
      expect(result.out).toContain('SRS_DATABASE_TOKEN=token-for-site-test')
      const { client, close } = await logInOn(join(at, 'turso', 'site-test.db'), join(at, 'schemas'), env.OPAQUE_SERVER_SETUP)
      try {
        const note = await client.get<{ data: { attributes: { body: string } }, included: { attributes: { name: string } }[] }>('/note/0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c01?include=tag')
        expect(note.data.attributes.body).toBe('first')
        expect(note.included.map(x => x.attributes.name)).toEqual(['cisco'])
      } finally {
        await close()
      }
    } finally {
      await rm(at, { recursive: true, force: true })
    }
  })

  test('publish refuses a document the API refuses, leaves no file, and never replaces a database with tables', async () => {
    const { at, env } = await publishing()
    try {
      await mkdir(join(at, 'documents'))
      await Bun.write(join(at, 'documents', '1-bad.json'), JSON.stringify({ data: { type: 'note', attributes: { body: 'no tag' } } }))
      const bad = await run(['publish', 'bad-test', '--owner', 'paul', '--data', 'documents', '--no-upload'], at, env)
      expect(bad.code).toBe(1)
      expect(bad.err).toContain('1-bad.json')
      expect(existsSync(join(at, 'bad-test.db'))).toBe(false)

      const taken = await openDatabase(join(at, 'turso', 'taken.db'))
      await taken.exec('CREATE TABLE customer (id integer primary key)')
      await (taken as unknown as { close: () => Promise<void> }).close?.()
      const refused = await run(['publish', 'taken', '--owner', 'paul', '--data', join(import.meta.dir, 'fixtures/publish/documents')], at, env)
      expect(refused.err).toContain('not empty')
      expect(existsSync(join(at, 'taken.db'))).toBe(false)

      const local = await run(['publish', 'local-test', '--owner', 'paul', '--data', join(import.meta.dir, 'fixtures/publish/documents'), '--no-upload'], at, env)
      expect(local.code).toBe(0)
      expect(existsSync(join(at, 'local-test.db'))).toBe(true)
      expect(readdirSync(join(at, 'turso')).filter(x => x.endsWith('.db'))).toEqual(['taken.db'])
    } finally {
      await rm(at, { recursive: true, force: true })
    }
  })

  // Page functions run in the browser.
  type Page = { querySelector: (s: string) => { textContent: string | null } | null, querySelectorAll: (s: string) => { length: number } }

  test.skipIf(!chrome)('serves the console page, which uses the server from a real browser', async () => {
    const consolePort = freePort()
    const page = Bun.spawn([program!, 'console', '--port', String(consolePort)], { cwd: dir, env: { PATH: process.env.PATH ?? '' }, stdout: 'pipe', stderr: 'pipe' })
    const { child, url } = await serve(dir, { ...keys, SRS_CORS_ORIGINS: `http://127.0.0.1:${consolePort}`, DB_PATH: 'console.db' })
    const browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })
    try {
      const tab = await browser.newPage()
      const errors: string[] = []
      tab.on('pageerror', e => errors.push(String(e)))
      tab.on('console', m => { if (m.type() === 'error') errors.push(m.text()) })
      await tab.goto(`http://127.0.0.1:${consolePort}/?pin=${fingerprint}&server=${url}`)
      const logged = () => tab.$$eval('#log div', d => d.length)
      const step =
        async (action: () => Promise<unknown>) => {
          const before = await logged()
          await action()
          await tab.waitForFunction(n => (globalThis as unknown as { document: Page }).document.querySelectorAll('#log div').length > n, before, { timeout: 30_000 })
          return tab.textContent('#response-status')
        }
      const status = (pattern: string) =>
        tab.waitForFunction(p => new RegExp(p).test((globalThis as unknown as { document: Page }).document.querySelector('#account-status')!.textContent!), pattern, { timeout: 30_000 })

      await step(() => tab.click('#connect'))
      expect(await tab.textContent('#server-status')).toContain('Connected')
      await tab.fill('#username', 'browser')
      await tab.fill('#password', 'correct horse battery staple')
      await tab.click('#register')
      await status('Logged in')
      await tab.selectOption('#resource', 'note')
      await tab.fill('#body', JSON.stringify({ data: { type: 'note', attributes: { title: 'from a browser' } } }))
      expect(await step(() => tab.click('#create'))).toBe('201')
      await tab.fill('#body', JSON.stringify({ data: { type: 'note', attributes: { title: 'edited in a browser' } } }))
      expect(await step(() => tab.click('#update'))).toBe('200')
      expect(await step(() => tab.click('#list'))).toBe('200')
      expect(await tab.textContent('#response')).toContain('edited in a browser')
      expect(await step(() => tab.click('#delete'))).toBe('204')
      await tab.click('#logout')
      await status('Logged out')
      await tab.fill('#password', 'correct horse battery staple')
      await tab.click('#login')
      await status('Logged in')
      expect(errors).toEqual([])
    } finally {
      await browser.close()
      await stop(child)
      page.kill()
      await page.exited
    }
  }, 120_000)
})
