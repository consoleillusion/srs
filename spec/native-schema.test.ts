import { describe, expect, test } from 'bun:test'
import { mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { buildSchemaTs } from '../src/db/build-schema.ts'
import { loadSchemasTs } from '../src/db/load-schemas.ts'
import { META_SCHEMA } from '../src/db/meta-schema.ts'
import { databaseObjects, planMigration, stateOf } from '../src/db/migration-plan.ts'
import type { BuiltSchema, JSONSchema, LoadedSchema } from '../src/db/schema-types.ts'
import { loadNative } from '../src/native/index.ts'
import { chooseSchemaEngine, rustBuildSchema, rustLoadSchemas, rustMigration, schemaEngine } from '../src/native/schema.ts'

const native = loadNative()
const root = resolve(fileURLToPath(new URL('..', import.meta.url)))
const systemRoot = join(root, 'src/schema/system')

/** JSON with object keys sorted, so two results compare by content. */
const canonical =
  (value: unknown): string =>
    JSON.stringify(value, (_, x) =>
      x && typeof x === 'object' && !Array.isArray(x)
        ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0))
        : x)

/** The key order of every table's properties and relations, which decides column and join order. */
const keyOrder =
  (built: BuiltSchema) =>
    built.orderedTables.map(x =>
      [x.tableName, Object.keys(x.schema.properties ?? {}), Object.keys(x.relations), x.columns.map(c => c.columnName)])

/** What a call gave: its value, or its error message. */
const attempt =
  async <T>(run: () => T | Promise<T>): Promise<{ value?: T, error?: string }> => {
    try {
      return { value: await run() }
    } catch (error) {
      return { error: (error as Error).message }
    }
  }

const loadBoth =
  async (targets: string[]) => {
    const ts = await attempt(() => loadSchemasTs({ schemaDir: targets }))
    const rust = await attempt(() => rustLoadSchemas({ targets: targets.map(x => resolve(x)), systemRoot, packageRoot: root, cwd: process.cwd() }))
    return { ts, rust }
  }

/** Schema files written to a temporary folder, as a project would have them. */
const folderOf =
  async (files: Record<string, string>) => {
    const dir = await mkdtemp(join(tmpdir(), 'srs-native-schema-'))
    await Promise.all(Object.entries(files).map(([name, text]) => writeFile(join(dir, name), text)))
    return dir
  }

const inlineFolder =
  (schemas: JSONSchema[]) =>
    folderOf(Object.fromEntries(schemas.map((x, i) => [`${String(i).padStart(2, '0')}.json`, JSON.stringify(x)])))

/** Expect both engines to load and build a folder the same way, or to fail with the same message. */
const expectSame =
  async (targets: string[]) => {
    const loaded = await loadBoth(targets)
    expect(loaded.rust.error).toBe(loaded.ts.error)
    if (loaded.ts.error) return 'load-error'
    expect(canonical(loaded.rust.value)).toBe(canonical(loaded.ts.value))
    const ts = await attempt(() => buildSchemaTs(loaded.ts.value!))
    const rust = await attempt(() => rustBuildSchema(loaded.ts.value!))
    expect(rust.error).toBe(ts.error)
    if (ts.error) return 'build-error'
    expect(canonical(rust.value)).toBe(canonical(ts.value))
    expect(keyOrder(rust.value!)).toEqual(keyOrder(ts.value!))
    const fresh = rustMigration(rust.value!, {})
    const wanted = databaseObjects(ts.value!)
    expect(fresh.statements).toEqual(planMigration(wanted, {}))
    expect(canonical(fresh.state)).toBe(canonical(stateOf(wanted)))
    return 'built'
  }

/** Every inline schema set in the conformance cases. */
const caseSchemas =
  async () => {
    const sets: { name: string, schemas: JSONSchema[] }[] = []
    const walk =
      async (dir: string) => {
        for (const entry of await readdir(dir, { withFileTypes: true })) {
          const path = join(dir, entry.name)
          if (entry.isDirectory()) await walk(path)
          else if (entry.name.endsWith('.json')) {
            const input = JSON.parse(await readFile(path, 'utf8')).input ?? {}
            for (const key of ['schemas', 'before', 'after'])
              if (Array.isArray(input[key])) sets.push({ name: `${path.slice(root.length + 1)} ${key}`, schemas: input[key] })
          }
        }
      }
    for (const suite of ['schema', 'query', 'access', 'http']) await walk(join(root, 'conformance', suite))
    return sets
  }

describe('schema engine setting', () => {
  test('the process uses the engine SRS_IMPL_SCHEMA names', () => {
    expect(schemaEngine).toBe(process.env.SRS_IMPL_SCHEMA === 'rust' ? 'rust' : 'ts')
  })

  test('refuses anything but ts or rust', () => {
    expect(chooseSchemaEngine('')).toBe('ts')
    expect(() => chooseSchemaEngine('go')).toThrow('SRS_IMPL_SCHEMA must be ts or rust')
  })
})

describe.skipIf(!native)('Rust and TypeScript schema engines agree', () => {
  test('on the meta-schema they check files against', async () => {
    const rustCopy = JSON.parse(await readFile(join(root, 'crates/srs-schema/src/meta-schema.json'), 'utf8'))
    expect(rustCopy).toEqual(JSON.parse(JSON.stringify(META_SCHEMA)))
  })

  test('on the bundled schemas and every fixture folder', async () => {
    const folders =
      [ 'src/schema', 'spec/fixtures/one-of', 'spec/fixtures/required-many', 'spec/fixtures/declared-keys'
      , 'spec/fixtures/publish/schemas'
      ]
    for (const folder of folders) expect(await expectSame([join(root, folder)])).toBe('built')
  })

  test('on every schema set in the conformance cases, including the ones that fail', async () => {
    const outcomes: Record<string, number> = {}
    for (const { name, schemas } of await caseSchemas()) {
      const dir = await inlineFolder(schemas)
      try {
        const outcome = await expectSame([dir]).catch(error => {
          throw new Error(`${name}: ${(error as Error).message}`)
        })
        outcomes[outcome] = (outcomes[outcome] ?? 0) + 1
      } finally {
        await rm(dir, { recursive: true, force: true })
      }
    }
    expect(outcomes.built).toBeGreaterThan(30)
    expect(outcomes['build-error']).toBeGreaterThan(5)
  })

  test('on YAML files, several documents, $ref to files and $defs, and file errors', async () => {
    const yamlSets: Record<string, string>[] =
      [ { 'a.yaml': 'title: Person\ntype: object\n$defs:\n  count: { type: integer }\nproperties:\n  email: { $ref: email.yaml }\n  visits: { $ref: "#/$defs/count" }\n'
        , 'email.yaml': 'type: string\nformat: email\n'
        }
      , { 'two.yaml': 'title: Magazine\ntype: object\nproperties:\n  name: { type: string }\n---\ntitle: Issue\ntype: object\nproperties:\n  number: { type: integer, default: 1.0 }\nx-relations:\n  magazine: { table: magazine, cardinality: one, required: true }\n' }
      , { 'bad.yaml': 'title: Person\ntype: object\nproperties:\n  email: { $ref: missing.yaml }\n' }
      , { 'empty.yaml': '' }
      , { 'notes.txt': 'hello' }
      , { 'list.json': '[1, 2]' }
      , { 'bad.json': '{"title": "Note", "properties": {"a": {"type": "string", "x-colour": "red"}}, "propertes": {}}' }
      , { 'ok.json': '{"title": "Note", "properties": {"when": {"type": "string", "format": "date-time", "default": "2026-01-02T03:04:05Z"}, "tags": {"type": "array", "default": [1.5, "x"]}, "n": {"type": "number", "default": 2.50}}}' }
      , { 'README.md': '# ignored', '.hidden.json': '{}', 'note.test.json': '{}', 'note.json': '{"title": "Note", "type": "object"}' }
      ]
    for (const files of yamlSets) {
      const dir = await folderOf(files)
      try {
        await expectSame([dir])
      } finally {
        await rm(dir, { recursive: true, force: true })
      }
    }
    expect((await loadBoth(['/no/such/folder'])).rust.error).toBe('Schema path not found: /no/such/folder')
  })

  test('on migrations between every pair of schema sets in a migrate case', async () => {
    for (const { name, schemas } of (await caseSchemas()).filter(x => x.name.includes('/migrate/'))) {
      const dir = await inlineFolder(schemas)
      try {
        const loaded = await loadSchemasTs({ schemaDir: dir })
        const built = buildSchemaTs(loaded)
        for (const other of await caseSchemas().then(sets => sets.filter(x => x.name.includes('/migrate/')))) {
          const otherDir = await inlineFolder(other.schemas)
          try {
            const before = databaseObjects(buildSchemaTs(await loadSchemasTs({ schemaDir: otherDir })))
            const recorded = stateOf(before)
            const rust = rustMigration(rustBuildSchema(loaded), recorded)
            expect(rust.statements, `${other.name} → ${name}`).toEqual(planMigration(databaseObjects(built), recorded))
          } finally {
            await rm(otherDir, { recursive: true, force: true })
          }
        }
      } finally {
        await rm(dir, { recursive: true, force: true })
      }
    }
  })

  test('a Rust-built schema keeps the objects TypeScript shares', async () => {
    const built = rustBuildSchema(await loadSchemasTs({ schemaDir: join(root, 'src/schema') }))
    const table = built.orderedTables.find(x => Object.keys(x.relations).length > 0)!
    expect(built.tables[table.key]).toBe(table)
    expect(table.relations).toBe(table.schema['x-relations']!)
    const column = table.columns.find(x => table.schema.properties?.[x.key])!
    expect(column.schema).toBe(table.schema.properties![column.key]!)
  })
})

export type { LoadedSchema }
