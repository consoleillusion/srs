/**
 * The Rust schema engine (`crates/srs-schema`) through the native module,
 * used by `loadSchemas`, `buildSchema` and migration generation when
 * `SRS_IMPL_SCHEMA=rust` (design book, Implementation plan). `ts` is the
 * default. With `rust`, the native module must be built
 * (`bun run build:native`) or the server does not start.
 *
 * Values cross as JSON text, then the objects TypeScript shares between
 * places (a table in `tables` and `orderedTables`, a relation in its schema
 * and in `relations`, a column's property) are joined up again, so the
 * result has the same shape as the TypeScript engine's.
 *
 * @module
 */
import type { ObjectState } from '../db/migration-plan.ts'
import type { BuiltSchema, LoadedSchema, TableDef } from '../db/schema-types.ts'
import { loadNative, nativeFileName, type NativeModule } from './index.ts'

/** Which schema engine a process uses. */
export type SchemaImplementation = 'ts' | 'rust'

/**
 * The schema engine chosen by a setting.
 *
 * @param setting - The value of `SRS_IMPL_SCHEMA`; empty means `ts`.
 * @throws When the setting is not `ts` or `rust`, or is `rust` and the native module is not built.
 */
export const chooseSchemaEngine =
  (setting: string | undefined): SchemaImplementation => {
    const choice = setting === undefined || setting === '' ? 'ts' : setting
    if (choice !== 'ts' && choice !== 'rust')
      throw new Error(`SRS_IMPL_SCHEMA must be ts or rust, not ${JSON.stringify(setting)}`)
    if (choice === 'rust' && !loadNative())
      throw new Error(`SRS_IMPL_SCHEMA=rust needs native/${nativeFileName()}: run \`bun run build:native\``)
    return choice
  }

/** The schema engine this process uses, chosen once at start from `SRS_IMPL_SCHEMA`. */
export const schemaEngine: SchemaImplementation = chooseSchemaEngine(process.env.SRS_IMPL_SCHEMA)

const native = (): NativeModule => loadNative()!

/** Join up the objects the TypeScript engine shares between places. */
const relink =
  (built: BuiltSchema): BuiltSchema => {
    const byName = new Map(Object.values(built.tables).map(x => [x.tableName, x]))
    built.orderedTables = built.orderedTables.map(x => byName.get(x.tableName) ?? x)
    const relinkColumns =
      (table: TableDef) => {
        for (const column of table.columns) {
          const property = table.schema.properties?.[column.key]
          if (property) column.schema = property
        }
      }
    for (const table of Object.values(built.tables)) {
      if (table.schema['x-relations']) table.relations = table.schema['x-relations']
      relinkColumns(table)
    }
    for (const view of Object.values(built.authoredViews)) relinkColumns(view)
    return built
  }

/**
 * Load schema files with the Rust engine.
 *
 * @param options - The folders or files to load, the system schema folder, the package root and the working folder.
 */
export const rustLoadSchemas =
  async (options: { targets: string[], systemRoot: string, packageRoot: string, cwd: string }): Promise<LoadedSchema[]> =>
    JSON.parse(native().schemaLoad(JSON.stringify(options)))

/**
 * Build loaded schemas with the Rust engine.
 *
 * @param loaded - The loaded schemas.
 */
export const rustBuildSchema =
  (loaded: LoadedSchema[]): BuiltSchema =>
    relink(JSON.parse(native().schemaBuild(JSON.stringify(loaded))))

/**
 * Plan the migration from a recorded state to a built schema with the Rust engine.
 *
 * @param built - The built schema.
 * @param recorded - The state recorded by the last migration.
 * @returns The statements and the state to record.
 */
export const rustMigration =
  (built: BuiltSchema, recorded: ObjectState): { statements: string[], state: ObjectState } =>
    JSON.parse(native().schemaMigration(JSON.stringify(built), JSON.stringify(recorded)))
