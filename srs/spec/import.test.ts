import { afterAll, describe, expect, test } from 'bun:test'
import { connect } from '@tursodatabase/database'
import { createHash } from 'node:crypto'
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { importSchemas } from '../src/commands.ts'
import { buildSchema } from '../src/db/build-schema.ts'
import { generateMigrations } from '../src/db/generate-migration.ts'
import { copyRows, planImport } from '../src/db/import.ts'
import { loadSchemas } from '../src/db/load-schemas.ts'
import { applyMigrations } from '../src/db/migrate.ts'
import { createApp } from '../src/server/app/index.ts'
import { createRowDatabase } from '../src/server/database.ts'
import { writeShopDatabase } from './fixtures/shop-db.ts'
import { writeTursoDatabase } from './fixtures/turso-db.ts'
import { signIn } from './helpers/session.ts'
import { opaqueServerSetup } from './helpers/test-server.ts'

const scratch: string[] = []
afterAll(async () => { for (const dir of scratch) await rm(dir, { recursive: true, force: true }) })
const folder = async () => { const dir = await mkdtemp(join(tmpdir(), 'srs-import-')); scratch.push(dir); return dir }
const digest = async (file: string) => createHash('sha256').update(await readFile(file)).digest('hex')

/** Import a database's schemas (the shop database unless another writer is given) and build a server on them, as the commands do. */
const imported =
  async (write: (file: string) => unknown = writeShopDatabase) => {
    const dir = await folder()
    const source = join(dir, 'source.db')
    await write(source)
    const out = join(dir, 'schemas')
    const log = console.log
    console.log = () => {}
    try { await importSchemas({ file: source, out, report: join(dir, 'import-report.md') }) } finally { console.log = log }
    const loaded = await loadSchemas({ schemaDir: out })
    const migrations = join(dir, 'migrations')
    await generateMigrations(migrations, loaded)
    const connection = await connect(':memory:', { experimental: ['views', 'custom_types', 'encryption', 'vacuum'] })
    await connection.exec('PRAGMA foreign_keys = ON')
    await applyMigrations(connection, migrations)
    const db = createRowDatabase(connection)
    const built = buildSchema(loaded)
    const app = createApp({ built, db, opaqueServerSetup, requireSession: true })
    return { dir, source, out, loaded, migrations, connection, db, built, app }
  }

describe('import', () => {
  test('writes one schema per table, keeping keys and foreign keys, and reports what it left out', async () => {
    const { dir, out } = await imported()
    expect((await readdir(out)).sort()).toEqual(['customers.yaml', 'order_items.yaml', 'orders.yaml', 'products.yaml', 'user_imported.yaml'])
    const orders = await readFile(join(out, 'orders.yaml'), 'utf8')
    expect(orders).toContain('x-primary: true')
    expect(orders).toContain('foreignKey: customer')
    expect(orders).toContain('onDelete: cascade')
    expect(orders).toContain('owner_source:')
    const report = await readFile(join(dir, 'import-report.md'), 'utf8')
    for (const expected of ['big_orders', 'user_imported', 'composite primary key', 'CHECK constraints', 'orders_placed', 'CURRENT_TIMESTAMP'])
      expect(report).toContain(expected)
  })

  test('the written schemas build, and building them again changes nothing', async () => {
    const { loaded, migrations } = await imported()
    expect((await generateMigrations(migrations, loaded)).migration).toBeUndefined()
  })

  test('rows are copied with their keys, owned by one user, and served by the API', async () => {
    const { source, app, db, built, connection } = await imported()
    const before = await digest(source)
    const paul = await signIn(app, 'paul')
    const counts = await copyRows(source, await planImport(source), db, built.orderedTables, paul.userId)
    expect(counts).toEqual({ customers: 2, products: 2, orders: 2, order_items: 3, user_imported: 1 })
    expect(await digest(source)).toBe(before)

    const customer = await (await paul.request('GET', '/customers/7')).json() as { data: { attributes: Record<string, unknown> } }
    expect(customer.data.attributes).toMatchObject({ name: 'Ada', email: 'ada@example.com', active: true, created_at: Date.UTC(2024, 4, 1, 10) })
    const order = await (await paul.request('GET', '/orders/100?include=customers')).json() as { data: { relationships: { customers: { data: unknown } } }, included: { id: string }[] }
    expect(order.data.relationships.customers.data).toEqual({ type: 'customers', id: '7' })
    expect(order.included.map(x => x.id)).toEqual(['7'])
    const items = await (await paul.request('GET', '/order_items?filter[products.title]=Lamp')).json() as { data: unknown[] }
    expect(items.data).toHaveLength(2)
    expect((await paul.request('GET', '/products/DESK-2')).status).toBe(200)

    const bob = await signIn(app, 'bob')
    expect((await bob.request('GET', '/customers/7')).status).toBe(404)

    const audit = await (await connection.prepare("SELECT resource FROM audit_log WHERE action = 'import' ORDER BY rowid")).all() as { resource: string }[]
    expect(audit.map(x => x.resource)).toEqual(['customers', 'products', 'orders', 'order_items', 'user_imported'])

    await expect(copyRows(source, await planImport(source), db, built.orderedTables, paul.userId)).rejects.toThrow('already has rows')
  })

  test('refuses to overwrite schema files without --force, and writes the same files again with it', async () => {
    const { source, out, dir } = await imported()
    const first = await readFile(join(out, 'orders.yaml'), 'utf8')
    const quiet = async (run: () => Promise<unknown>) => { const log = console.log; console.log = () => {}; try { return await run() } finally { console.log = log } }
    await expect(quiet(() => importSchemas({ file: source, out, report: join(dir, 'r.md') }))).rejects.toThrow('--force')
    await quiet(() => importSchemas({ file: source, out, force: true, report: join(dir, 'r.md') }))
    expect(await readFile(join(out, 'orders.yaml'), 'utf8')).toBe(first)
  })

  test('reads a file written by the Turso engine: uuid keys become row ids and keep their values, uuid foreign keys become relations', async () => {
    const { dir, source, out, app, db, built } = await imported(writeTursoDatabase)
    const note = await readFile(join(out, 'note.yaml'), 'utf8')
    expect(note).not.toContain('x-primary')
    expect(note).toContain('format: uuid')
    expect(note).toMatch(/tag:\s+table: tag\s+cardinality: one\s+foreignKey: tag_id\s+required: true\s+onDelete: cascade/)
    expect(await readFile(join(dir, 'import-report.md'), 'utf8')).toContain('note.Id is a uuid primary key')

    const before = await digest(source)
    const paul = await signIn(app, 'paul')
    expect(await copyRows(source, await planImport(source), db, built.orderedTables, paul.userId)).toEqual({ tag: 2, note: 2 })
    expect(await digest(source)).toBe(before)

    const first = await (await paul.request('GET', '/note/0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c01?include=tag')).json() as
      { data: { attributes: Record<string, unknown>, relationships: { tag: { data: unknown } } }, included: { attributes: { name: string } }[] }
    expect(first.data.attributes).toMatchObject({ body: 'first', source: '0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9cff', links: [{ url: 'https://example.com', n: 1.5 }] })
    expect(first.data.relationships.tag.data).toEqual({ type: 'tag', id: '01a1963d-462a-7781-99a0-6245abad7928' })
    expect(first.included.map(x => x.attributes.name)).toEqual(['cisco'])
    const linux = await (await paul.request('GET', '/note?filter[tag.name]=linux')).json() as { data: { id: string }[] }
    expect(linux.data.map(x => x.id)).toEqual(['0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c02'])
  })
})
