import { describe, expect, test } from 'bun:test'
import { mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { buildSchemaTs } from '../src/db/build-schema.ts'
import { loadSchemasTs } from '../src/db/load-schemas.ts'
import type { BuiltSchema, JSONSchema } from '../src/db/schema-types.ts'
import { loadNative, type NativeRegistry } from '../src/native/index.ts'
import { accessEngine, chooseImplementation, queryEngine, statementFromJson, statementToJson } from '../src/native/query.ts'
import type { RowDatabase } from '../src/server/database.ts'
import { listQueryToJson, parseListQuery } from '../src/server/query.ts'
import { listRows, readRow, readRowsByIds } from '../src/server/read.ts'
import { buildRegistry, type Registry, type ResourceMeta } from '../src/server/registry.ts'
import { deleteScope, granted, readScope, writeScope, type Viewer } from '../src/server/scope.ts'

const native = loadNative()
const root = resolve(fileURLToPath(new URL('..', import.meta.url)))
const comparing = queryEngine === 'ts' && accessEngine === 'ts'

/** A statement as comparable JSON. */
const plain = (statement: { sql: string, params: unknown[] }) => statementToJson(statement)

/** A database that records every statement and returns nothing. */
const recorder =
  () => {
    const calls: unknown[] = []
    const db: RowDatabase =
      { all: async (sql, params = []) => { calls.push(plain({ sql, params })); return [] }
      , get: async (sql, params = []) => { calls.push(plain({ sql, params })); return { count: 0 } }
      , run: async (sql, params = []) => { calls.push(plain({ sql, params })); return { changes: 0 } as never }
      }
    return { calls, db }
  }

/** What a call gave: its value, or its error's detail. */
const attempt =
  async <T>(run: () => T | Promise<T>): Promise<{ value?: T, error?: string }> => {
    try {
      return { value: await run() }
    } catch (error) {
      return { error: (error as Error).message }
    }
  }

/** Every schema set that builds: the bundled schemas and the conformance cases'. */
const schemaSets =
  async () => {
    const sets: { name: string, built: BuiltSchema }[] = []
    const buildFolder =
      async (name: string, dir: string) => {
        const result = await attempt(async () => buildSchemaTs(await loadSchemasTs({ schemaDir: dir })))
        if (result.value) sets.push({ name, built: result.value })
      }
    await buildFolder('src/schema', join(root, 'src/schema'))
    const walk =
      async (dir: string) => {
        for (const entry of await readdir(dir, { withFileTypes: true })) {
          const path = join(dir, entry.name)
          if (entry.isDirectory()) await walk(path)
          else if (entry.name.endsWith('.json')) {
            const schemas = JSON.parse(await readFile(path, 'utf8')).input?.schemas as JSONSchema[] | undefined
            if (!Array.isArray(schemas)) continue
            const folder = await mkdtemp(join(tmpdir(), 'srs-native-query-'))
            try {
              await Promise.all(schemas.map((x, i) => writeFile(join(folder, `${i}.json`), JSON.stringify(x))))
              await buildFolder(path.slice(root.length + 1), folder)
            } finally {
              await rm(folder, { recursive: true, force: true })
            }
          }
        }
      }
    for (const suite of ['query', 'access', 'http']) await walk(join(root, 'conformance', suite))
    return sets
  }

const USER = '01900000-0000-7000-8000-00000000000a'

/** Viewers covering each branch of the access rules for a resource. */
const viewersFor =
  (resource: ResourceMeta): Viewer[] =>
    [ {}
    , { anonymous: true }
    , { userId: USER }
    , { userId: USER, signed: true }
    , ...Object.keys(resource.access.roles).map(role => ({ userId: USER, roles: [role], signed: true }))
    , { userId: USER, roles: ['nobody'] }
    ]

const SAMPLE_VALUES = ['1', 'abc', 'true', 'false', '2024-01-02T03:04:05Z', '2024-01-02', '1700000000000', '1,2', '', ' 7 ', '0x10', '1e3', 'a%b_c\\']

/** Query strings exercising each part of the list query for a resource. */
const queriesFor =
  (resource: ResourceMeta, registry: Registry): string[] => {
    const queries =
      [ '', 'page[number]=2&page[size]=5', 'page[size]=0', 'page[size]=101', 'page[number]=x', 'page[total]=false'
      , 'page[total]=maybe', 'sort=', 'sort=nope', 'filter[nope]=1', 'filter[id][like]=1', 'filter=1', 'fields[nope]=a'
      , 'include=nope', 'include=a.b.c.d', 'filter[a.b.c.d.e]=1'
      ]
    for (const column of resource.columns) {
      queries.push(`sort=${column}`, `sort=-${column},id`)
      for (const operator of ['eq', 'ne', 'gt', 'ge', 'lt', 'le', 'in', 'nin', 'contains', 'starts', 'ends', 'null'])
        for (const value of SAMPLE_VALUES)
          queries.push(`filter[${column}][${operator}]=${encodeURIComponent(value)}`)
    }
    for (const [label, relationship] of Object.entries(resource.relationships)) {
      queries.push(`include=${label}`, `fields[${resource.type}]=${label}`, `fields[${resource.type}]=${[...resource.attributes, label].join(',')}`)
      const target = registry.get(relationship.type)
      if (!target) continue
      for (const column of target.columns.slice(0, 4))
        queries.push(`filter[${label}.${column}]=1`, `filter[${label}.${column}][null]=true`)
      for (const [next] of Object.entries(target.relationships).slice(0, 2))
        queries.push(`include=${label}.${next}`, `filter[${label}.${next}.id]=${USER}`)
    }
    queries.push(`fields[${resource.type}]=${resource.attributes.join(',')}`)
    return queries
  }

describe('query and access settings', () => {
  test('the process uses the engines the settings name', () => {
    expect(queryEngine).toBe(process.env.SRS_IMPL_QUERY === 'rust' ? 'rust' : 'ts')
    expect(accessEngine).toBe(process.env.SRS_IMPL_ACCESS === 'rust' ? 'rust' : 'ts')
  })

  test('refuses anything but ts or rust', () => {
    expect(chooseImplementation('SRS_IMPL_QUERY', '')).toBe('ts')
    expect(() => chooseImplementation('SRS_IMPL_QUERY', 'go')).toThrow('SRS_IMPL_QUERY must be ts or rust')
  })
})

describe.skipIf(!native || !comparing)('Rust and TypeScript query and access engines agree', () => {
  test('on every list query, scope and read for every resource of every schema set', async () => {
    let compared = 0
    for (const { name, built } of await schemaSets()) {
      const registry = buildRegistry(built)
      const rust: NativeRegistry = new native!.NativeRegistry(JSON.stringify(built))
      const tables = new Map(built.orderedTables.map(x => [x.tableName, x]))
      for (const resource of registry.resources.values()) {
        const where = `${name} ${resource.type}`
        for (const viewer of viewersFor(resource)) {
          const viewerText = JSON.stringify({ userId: viewer.userId ?? null, anonymous: viewer.anonymous === true, roles: viewer.roles ?? [], signed: viewer.signed === true })
          expect(JSON.parse(rust.readScope(viewerText, resource.type, '')), `${where} read`).toEqual(plain(readScope(viewer, resource, registry)))
          expect(JSON.parse(rust.readScope(viewerText, resource.type, 'f1')), `${where} read f1`).toEqual(plain(readScope(viewer, resource, registry, 'f1')))
          expect(JSON.parse(rust.writeScope(viewerText, resource.type)), `${where} write`).toEqual(plain(writeScope(viewer, resource)))
          expect(JSON.parse(rust.deleteScope(viewerText, resource.type)), `${where} delete`).toEqual(plain(deleteScope(viewer, resource)))
          for (const operation of ['read', 'create', 'update', 'delete'] as const)
            expect(rust.granted(viewerText, resource.type, operation)).toBe(granted(viewer, resource, operation))
        }

        const viewer: Viewer = { userId: USER }
        const scope = readScope(viewer, resource, registry)
        const scopeFor = (target: ResourceMeta, alias: string) => readScope(viewer, target, registry, alias)
        for (const text of queriesFor(resource, registry)) {
          const params = new URLSearchParams(text)
          const ts = await attempt(() => parseListQuery(params, resource, registry))
          const parsed = JSON.parse(rust.parseListQuery(resource.type, JSON.stringify([...params])))
          if (ts.error) {
            expect(parsed.error?.detail, `${where} ?${text}`).toBe(ts.error)
            continue
          }
          expect(parsed.query, `${where} ?${text}`).toEqual(JSON.parse(JSON.stringify(listQueryToJson(ts.value!))))
          const { calls, db } = recorder()
          const listed = await attempt(() => listRows(db, tables, resource, ts.value!, [scope], scopeFor))
          const hopScopes: Record<string, unknown> = {}
          for (const filter of ts.value!.filters)
            filter.path.forEach((hop, step) => { hopScopes[`${hop.to.type}|f${step}`] = plain(scopeFor(hop.to, `f${step}`)) })
          const statements =
            JSON.parse(rust.listStatements(
              resource.type, JSON.stringify(listQueryToJson(ts.value!)), JSON.stringify([plain(scope)]), JSON.stringify(hopScopes)))
          if (listed.error) {
            expect(statements.error?.detail, `${where} ?${text}`).toBe(listed.error)
            continue
          }
          expect(statements.error, `${where} ?${text}`).toBeUndefined()
          const rustCalls = [...statements.statements.count ? [statements.statements.count] : [], statements.statements.rows]
          expect(rustCalls, `${where} ?${text}`).toEqual(calls)
          compared++
        }

        const selection = { fields: new Map([[resource.type, new Set(resource.attributes.slice(0, 1))]]), include: Object.keys(resource.relationships).slice(0, 1) }
        const fullQuery = parseListQuery(new URLSearchParams(), resource, registry)
        for (const id of [USER, '42', 'not-a-key', '']) {
          const { calls, db } = recorder()
          await readRow(db, tables, resource, fullQuery, id, scope)
          const rustRow = JSON.parse(rust.readRowStatement(resource.type, JSON.stringify({ fields: {}, include: fullQuery.include }), id, JSON.stringify(plain(scope))))
          expect([rustRow], `${where} row ${id}`).toEqual(calls)
        }
        const ids = Array.from({ length: 1203 }, (_, i) => `01900000-0000-7000-8000-${String(i).padStart(12, '0')}`)
        const { calls, db } = recorder()
        await readRowsByIds(db, tables, resource, selection, ids, scope)
        const rustRows =
          JSON.parse(rust.readRowsStatements(
            resource.type, JSON.stringify({ fields: { [resource.type]: [...selection.fields.get(resource.type)!] }, include: selection.include })
            , JSON.stringify(ids), JSON.stringify(plain(scope))))
        expect(rustRows, `${where} rows by id`).toEqual(calls)
      }
    }
    expect(compared).toBeGreaterThan(1000)
  }, 120_000)

  test('on reading dates, in the server time zone and in others', async () => {
    const { parseIsoTime } = await import('../src/db/time.ts')
    const values =
      [ '2024-02-30', '2024-02-29', '2023-02-29', '2024-13-01', '2024-01-02T03:04Z', '2024-01-02T03:04:05.123456Z'
      , '2024-01-02T03:04:05.1239Z', '2024-01-02T03:04', '2024-01-02T03:04:05', '2024-01-02T03:04:05+13:00'
      , '2024-01-02T03:04:05-03:30', '2024-01-02T24:00:00Z', '0000-01-01', '0099-06-01T12:00', '2024-01-02t03:04:05z'
      , '2026-09-27T02:30', '2026-04-05T02:30', '2026-03-08T02:30', '2026-11-01T01:30', '1,2', ' 7 '
      , '2024-01-02T03:04:05+24:00', ''
      ]
    for (const value of values) expect(native!.isoTime(value), value).toEqual(parseIsoTime(value))
    for (const zone of ['Pacific/Auckland', 'America/New_York', 'UTC']) {
      const script =
        `const { parseIsoTime } = await import('${join(root, 'src/db/time.ts')}');`
        + `const { loadNative } = await import('${join(root, 'src/native/index.ts')}');`
        + `const values = ${JSON.stringify(values)};`
        + 'console.log(JSON.stringify(values.filter(x => !Object.is(loadNative().isoTime(x), parseIsoTime(x)))))'
      const result = Bun.spawnSync(['bun', '-e', script], { env: { ...process.env, TZ: zone } })
      expect(result.stdout.toString().trim(), zone).toBe('[]')
    }
  })

  test('scopes cross the boundary unchanged', () => {
    const scope = { sql: 'x = ?', params: [Buffer.from('0190', 'hex'), 3, 'a', null] }
    expect(statementFromJson(JSON.parse(JSON.stringify(statementToJson(scope))) as never)).toEqual(scope)
  })
})
