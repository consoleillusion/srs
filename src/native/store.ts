/**
 * Storage through Rust (`crates/srs-store`): with `SRS_IMPL_STORE=rust`,
 * `openDatabase` opens the embedded Turso file and `openRemote` connects to a
 * remote Turso database through the native module, so TypeScript reaches the
 * database only through it (design book, Implementation plan). `ts` is the
 * default. With `rust`, the native module must be built
 * (`bun run build:native`) or the server does not start.
 *
 * The objects returned have the shapes the rest of SRS already uses: the
 * embedded database's `prepare`, `exec`, `close` and `transactionAsync`, and
 * the remote connection's `all`, `get`, `run`, `exec` and `close`. Values
 * cross as the JavaScript drivers give them: numbers, text, `Buffer` for
 * bytes, `null`.
 *
 * @module
 */
import type { Row, RunResult, SqlConnection, SqlStatement } from '../server/database.ts'
import { loadNative, type NativeStore } from './index.ts'
import { chooseImplementation, type Implementation } from './query.ts'

/** The storage this process uses, from `SRS_IMPL_STORE`. */
export const storeEngine: Implementation = chooseImplementation('SRS_IMPL_STORE', process.env.SRS_IMPL_STORE)

/** A parameter as the drivers accept it: booleans as 1 or 0, bytes as a `Buffer`, anything else as text. */
const param =
  (value: unknown): unknown => {
    if (value === null || value === undefined) return null
    if (typeof value === 'boolean') return value ? 1 : 0
    if (typeof value === 'number') {
      if (!Number.isFinite(value)) throw new TypeError('Only finite numbers (not Infinity or NaN) can be passed as arguments')
      return value
    }
    if (typeof value === 'bigint' || typeof value === 'string') return value
    if (value instanceof ArrayBuffer) return Buffer.from(value)
    if (ArrayBuffer.isView(value) && !(value instanceof DataView))
      return Buffer.from(value.buffer, value.byteOffset, value.byteLength)
    return String(value)
  }

/** Rows as objects keyed by column name. */
const rowsOf =
  (outcome: { columns: string[], rows: unknown[][] }): Row[] =>
    outcome.rows.map(values => {
      const row: Row = {}
      outcome.columns.forEach((column, index) => { row[column] = values[index] })
      return row
    })

/** One statement at a time, in order. */
const createLock =
  () => {
    let tail: Promise<unknown> = Promise.resolve()
    return <T>(work: () => Promise<T>): Promise<T> => {
      const result = tail.then(work, work)
      tail = result.then(() => undefined, () => undefined)
      return result
    }
  }

/** Statements on a store, run through `exclusive`. */
const statementsOn =
  (store: NativeStore, exclusive: <T>(work: () => Promise<T>) => Promise<T>) => {
    const query = (sql: string, params: unknown[]) => exclusive(() => store.query(sql, params.map(param) as never))
    const prepare =
      async (sql: string): Promise<SqlStatement> => (
        { all: async (...params) => rowsOf(await query(sql, params))
        , get: async (...params) => rowsOf(await query(sql, params))[0]
        , run: async (...params): Promise<RunResult> => {
            const outcome = await query(sql, params)
            return { changes: outcome.changes, lastInsertRowid: outcome.lastInsertRowid }
          }
        })
    return { query, prepare, exec: (sql: string) => exclusive(() => store.exec(sql)) }
  }

/** The embedded database through Rust, shaped as `openDatabase`'s result is used. */
export type NativeDatabase =
  SqlConnection &
  { exec: (sql: string) => Promise<void>
  , close: () => Promise<void>
  }

/**
 * Open the embedded database file through Rust, with foreign keys on.
 *
 * @param path - The file, or `:memory:`.
 */
export const openNativeDatabase =
  async (path: string): Promise<NativeDatabase> => {
    const store = await loadNative()!.openEmbeddedStore(path)
    const lock = createLock()
    const outside = statementsOn(store, lock)
    const inside = statementsOn(store, work => work())
    return (
      { prepare: outside.prepare
      , exec: outside.exec
      , close: () => lock(() => store.close())
      , transactionAsync:
          fn => (...args) =>
            lock(async () => {
              await store.exec('BEGIN')
              try {
                const result = await (fn as (t: SqlConnection, ...rest: unknown[]) => Promise<unknown>)({ prepare: inside.prepare }, ...args)
                await store.exec('COMMIT')
                return result
              } catch (error) {
                await store.exec('ROLLBACK').catch(() => undefined)
                throw error
              }
            })
      })
  }

/** A remote connection through Rust, shaped as `@tursodatabase/serverless`'s `Connection` is used. */
export type NativeRemoteConnection =
  { all: (sql: string, ...params: unknown[]) => Promise<Row[]>
  , get: (sql: string, ...params: unknown[]) => Promise<Row | undefined>
  , run: (sql: string, ...params: unknown[]) => Promise<RunResult>
  , exec: (sql: string) => Promise<void>
  , close: () => Promise<void>
  }

/**
 * Connect to a remote Turso database through Rust.
 *
 * @param settings - Its URL and token.
 */
export const openNativeRemote =
  (settings: { url: string, authToken?: string }): NativeRemoteConnection => {
    const store = loadNative()!.openRemoteStore(settings.url, settings.authToken ?? null)
    const { query, exec } = statementsOn(store, createLock())
    return (
      { all: async (sql, ...params) => rowsOf(await query(sql, params))
      , get: async (sql, ...params) => rowsOf(await query(sql, params))[0]
      , run: async (sql, ...params) => {
          const outcome = await query(sql, params)
          return { changes: outcome.changes, lastInsertRowid: outcome.lastInsertRowid }
        }
      , exec
      , close: () => store.close()
      })
  }
