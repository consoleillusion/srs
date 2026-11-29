import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { cp, mkdir, mkdtemp, readdir, rm, stat } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { importSchemas, init } from '../src/commands.ts'
import { openDatabase } from '../src/db/open.ts'
import { publish } from '../src/publish.ts'
import { createResourceServerClient, memoryStorage } from '../src/client/index.ts'
import { createServerApp } from '../src/server/start.ts'
import { loadSchemas } from '../src/db/load-schemas.ts'
import { writeTursoDatabase } from './fixtures/turso-db.ts'
import { opaqueServerSetup } from './helpers/test-server.ts'

/** `publish` builds a database file, checks it and uploads it; the Turso CLI is spec/helpers/fake-turso.ts. */
const scratch: string[] = []
const saved = { ...process.env }
beforeAll(() => {
  process.env.OPAQUE_SERVER_SETUP = opaqueServerSetup
  process.env.SRS_TURSO_CLI = `bun ${resolve(import.meta.dir, 'helpers/fake-turso.ts')}`
})
afterAll(async () => {
  process.env = saved
  for (const dir of scratch) await rm(dir, { recursive: true, force: true })
})

const quiet = async <T>(run: () => Promise<T>) => {
  const log = console.log
  console.log = () => {}
  try { return await run() } finally { console.log = log }
}

/** A project initialised from `schemas`, and an empty fake Turso account. */
const project =
  async (schemas = resolve(import.meta.dir, 'fixtures/publish/schemas')) => {
    const dir = await mkdtemp(join(tmpdir(), 'srs-publish-test-'))
    scratch.push(dir)
    await cp(schemas, join(dir, 'schemas'), { recursive: true })
    await quiet(() => init({ schemas: [join(dir, 'schemas')], dir: join(dir, '.srs') }))
    const state = join(dir, 'turso')
    await mkdir(state)
    process.env.FAKE_TURSO_STATE = state
    delete process.env.FAKE_TURSO_FAIL_IMPORTS
    return { dir, srs: join(dir, '.srs'), state }
  }

/** Log in as `username` on a server over an uploaded database file, as the deployed site would. */
const logInOn =
  async (file: string, schemas: string, username: string, password: string) => {
    const db = await openDatabase(file)
    const app = await createServerApp({ loaded: await loadSchemas({ schemaDir: [schemas] }), db, transport: 'bearer' })
    const client = createResourceServerClient({ baseUrl: 'http://site', storage: memoryStorage(), fetch: async (input, init) => await app.fetch(input instanceof Request ? new Request(input, init) : new Request(input.toString(), init)) })
    await client.login({ username, password })
    return client
  }

const PASSWORD = 'a long owner password'

describe('publish', () => {
  test('--data: posts the documents as the owner, uploads, retries a failed upload, and the owner logs in on the result', async () => {
    const { dir, srs, state } = await project()
    process.env.FAKE_TURSO_FAIL_IMPORTS = '1'
    const result = await quiet(() =>
      publish({ database: 'site-test', owner: 'paul', password: PASSWORD, data: resolve(import.meta.dir, 'fixtures/publish/documents'), dir: srs, file: join(dir, 'site-test.db'), wait: 0 }))
    expect(result).toMatchObject({ rows: { tag: 2, note: 2 }, url: 'libsql://site-test-test.turso.io', token: 'token-for-site-test' })
    expect((await readdir(state)).filter(x => x.endsWith('.db'))).toEqual(['site-test.db'])

    const paul = await logInOn(join(state, 'site-test.db'), join(dir, 'schemas'), 'paul', PASSWORD)
    const note = await paul.get<{ data: { attributes: { body: string } }, included: { attributes: { name: string } }[] }>('/note/0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c01?include=tag')
    expect(note.data.attributes.body).toBe('first')
    expect(note.included.map(x => x.attributes.name)).toEqual(['cisco'])
  })

  test('--from: copies a Turso-engine file as import --data does', async () => {
    const source = await mkdtemp(join(tmpdir(), 'srs-publish-source-'))
    scratch.push(source)
    await writeTursoDatabase(join(source, 'app.db'))
    await quiet(() => importSchemas({ file: join(source, 'app.db'), out: join(source, 'schemas'), report: join(source, 'report.md') }))
    const { dir, srs, state } = await project(join(source, 'schemas'))
    const result = await quiet(() => publish({ database: 'from-test', owner: 'paul', password: PASSWORD, from: join(source, 'app.db'), dir: srs, file: join(dir, 'from-test.db'), wait: 0 }))
    expect(result.rows).toEqual({ tag: 2, note: 2 })
    const paul = await logInOn(join(state, 'from-test.db'), join(dir, 'schemas'), 'paul', PASSWORD)
    expect((await paul.get<{ data: unknown[] }>('/note')).data).toHaveLength(2)
  })

  test('never replaces a Turso database that holds tables, and builds nothing then', async () => {
    const { dir, srs, state } = await project()
    const taken = await openDatabase(join(state, 'taken.db'))
    await taken.exec('CREATE TABLE customer (id integer primary key)')
    await (taken as unknown as { close: () => Promise<void> }).close?.()
    await expect(quiet(() => publish({ database: 'taken', owner: 'paul', password: PASSWORD, data: resolve(import.meta.dir, 'fixtures/publish/documents'), dir: srs, file: join(dir, 'taken.db'), wait: 0 })))
      .rejects.toThrow('not empty')
    expect(await stat(join(dir, 'taken.db')).then(() => true, () => false)).toBe(false)
  })

  test('a document the API refuses stops the build, names the file, and leaves no database file', async () => {
    const { dir, srs } = await project()
    const documents = join(dir, 'documents')
    await mkdir(documents)
    await Bun.write(join(documents, '1-bad.json'), JSON.stringify({ data: { type: 'note', attributes: { body: 'no tag' } } }))
    await expect(quiet(() => publish({ database: 'bad-test', owner: 'paul', password: PASSWORD, data: documents, dir: srs, file: join(dir, 'bad-test.db'), upload: false })))
      .rejects.toThrow('1-bad.json')
    expect(await stat(join(dir, 'bad-test.db')).then(() => true, () => false)).toBe(false)
  })

  test('--no-upload builds and checks the file only', async () => {
    const { dir, srs, state } = await project()
    const result = await quiet(() => publish({ database: 'local-test', owner: 'paul', password: PASSWORD, data: resolve(import.meta.dir, 'fixtures/publish/documents'), dir: srs, file: join(dir, 'local-test.db'), upload: false }))
    expect(result).toEqual({ file: join(dir, 'local-test.db'), rows: { tag: 2, note: 2 } })
    expect(await readdir(state)).toEqual([])
  })
})
