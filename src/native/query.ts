/**
 * The Rust query compiler and access decisions (`crates/srs-query`) through
 * the native module (design book, Implementation plan).
 *
 * `SRS_IMPL_QUERY=rust` parses list queries and builds the SQL that reads
 * rows in Rust; `SRS_IMPL_ACCESS=rust` builds the access conditions
 * (`readScope`, `writeScope`, `deleteScope`) and the role and quick read
 * checks in Rust. `ts` is the default for both. With `rust`, the native
 * module must be built (`bun run build:native`) or the server does not start.
 * The SQL still runs in TypeScript until storage moves to Rust.
 *
 * @module
 */
import type { BuiltSchema } from '../db/schema-types.ts'
import type { Registry, ResourceMeta } from '../server/registry.ts'
import { loadNative, nativeFileName, type NativeRegistry } from './index.ts'

/** Which implementation a piece uses. */
export type Implementation = 'ts' | 'rust'

/**
 * The implementation a setting chooses.
 *
 * @param name - The setting's name, for messages.
 * @param setting - Its value; empty means `ts`.
 * @throws When the setting is not `ts` or `rust`, or is `rust` and the native module is not built.
 */
export const chooseImplementation =
  (name: string, setting: string | undefined): Implementation => {
    const choice = setting === undefined || setting === '' ? 'ts' : setting
    if (choice !== 'ts' && choice !== 'rust')
      throw new Error(`${name} must be ts or rust, not ${JSON.stringify(setting)}`)
    if (choice === 'rust' && !loadNative())
      throw new Error(`${name}=rust needs native/${nativeFileName()}: run \`bun run build:native\``)
    return choice
  }

/** The query compiler this process uses, from `SRS_IMPL_QUERY`. */
export const queryEngine: Implementation = chooseImplementation('SRS_IMPL_QUERY', process.env.SRS_IMPL_QUERY)

/** The access decisions this process uses, from `SRS_IMPL_ACCESS`. */
export const accessEngine: Implementation = chooseImplementation('SRS_IMPL_ACCESS', process.env.SRS_IMPL_ACCESS)

const handles = new WeakMap<Registry | ResourceMeta, NativeRegistry>()

/**
 * Give a registry its Rust twin, when either setting is `rust`.
 *
 * @param registry - The TypeScript registry.
 * @param built - The built schema it came from.
 */
export const attachNativeRegistry =
  (registry: Registry, built: BuiltSchema) => {
    if (queryEngine !== 'rust' && accessEngine !== 'rust') return
    const handle = new (loadNative()!.NativeRegistry)(JSON.stringify(built))
    handles.set(registry, handle)
    for (const resource of registry.resources.values()) handles.set(resource, handle)
  }

/**
 * The Rust twin of a registry.
 *
 * @param registry - A registry made by `buildRegistry`, or one of its resources.
 * @throws When the registry has none, which means neither setting was `rust` when it was made.
 */
export const nativeRegistry =
  (registry: Registry | ResourceMeta): NativeRegistry => {
    const handle = handles.get(registry)
    if (!handle) throw new Error('This registry was built without the Rust query and access engine')
    return handle
  }

/** A parameter as JSON for Rust: bytes become `{ "hex": … }`. */
const paramToJson =
  (value: unknown): unknown =>
    value instanceof Uint8Array ? { hex: Buffer.from(value).toString('hex') }
    : typeof value === 'boolean' ? Number(value)
    : typeof value === 'bigint' ? Number(value)
    : value ?? null

/** A parameter from Rust's JSON: `{ "hex": … }` becomes a `Buffer`, as `uuidToBuffer` makes. */
const paramFromJson =
  (value: unknown): unknown =>
    value !== null && typeof value === 'object' && 'hex' in value
      ? Buffer.from(String((value as { hex: string }).hex), 'hex')
      : value

/** SQL and its parameters. */
export type NativeStatement = { sql: string, params: unknown[] }

/** A scope or statement as JSON text for Rust. */
export const statementToJson =
  (statement: NativeStatement): unknown => ({ sql: statement.sql, params: statement.params.map(paramToJson) })

/** A scope or statement from Rust's JSON. */
export const statementFromJson =
  (statement: NativeStatement): NativeStatement => ({ sql: statement.sql, params: statement.params.map(paramFromJson) })
