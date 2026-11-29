/**
 * A local stand-in for a Turso Cloud database: an HTTP server speaking the
 * parts of the Hrana 3 protocol that `@tursodatabase/serverless` uses
 * (`/v3/cursor` and `/v3/pipeline`), over an embedded database file.
 *
 * It lets the remote code path, including server processes started by the
 * HTTP suite, be tested where Turso Cloud cannot be reached. It is not a
 * substitute for `bun run test:remote` against Turso Cloud itself: it shares
 * Turso's wire protocol, not its SQL engine.
 *
 * What it reproduces:
 * - typed values (`null`, `integer` as text, `float`, `text`, `blob` as base64);
 * - batch steps with `ok`, `not`, `and` and `is_autocommit` conditions;
 * - streams named by a baton; a stream inside a transaction holds the
 *   database until it commits or rolls back, and other streams wait;
 * - the bearer token: a request without it gets 401.
 *
 * Dropped connections are covered by spec/serverless.test.ts, which mocks the
 * driver; a local server cannot reset a socket the way a network does.
 *
 * @module
 */
import { connect, type Database } from '@tursodatabase/database'

type Value =
  | { type: 'null' }
  | { type: 'integer', value: string }
  | { type: 'float', value: number }
  | { type: 'text', value: string }
  | { type: 'blob', base64: string }

type Statement = { sql: string, args?: Value[], named_args?: { name: string, value: Value }[], want_rows?: boolean }
type Condition =
  | { type: 'ok', step: number }
  | { type: 'error', step: number }
  | { type: 'not', cond: Condition }
  | { type: 'and', conds: Condition[] }
  | { type: 'or', conds: Condition[] }
  | { type: 'is_autocommit' }
type Step = { stmt: Statement, condition?: Condition }

/** A running stand-in. */
export type TursoStub = {
  /** The URL to give as `SRS_DATABASE_URL`. */
  url: string
  /** The token to give as `SRS_DATABASE_TOKEN`. */
  token: string
  /** Every statement run, in order. */
  statements: string[]
  /** Stop the server. */
  stop: () => Promise<void>
}

/** A value as Hrana sends it. */
const encode =
  (value: unknown): Value => {
    if (value === null || value === undefined) return { type: 'null' }
    if (typeof value === 'bigint') return { type: 'integer', value: value.toString() }
    if (typeof value === 'number') return Number.isInteger(value) ? { type: 'integer', value: String(value) } : { type: 'float', value }
    if (typeof value === 'string') return { type: 'text', value }
    if (value instanceof Uint8Array) return { type: 'blob', base64: Buffer.from(value).toString('base64') }
    if (value instanceof ArrayBuffer) return { type: 'blob', base64: Buffer.from(new Uint8Array(value)).toString('base64') }
    return { type: 'text', value: String(value) }
  }

/** A value as the embedded database takes it. */
const decode =
  (value: Value): unknown => {
    switch (value.type) {
      case 'null': return null
      case 'integer': {
        const n = BigInt(value.value)
        return n >= BigInt(Number.MIN_SAFE_INTEGER) && n <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(n) : n
      }
      case 'float': return value.value
      case 'text': return value.value
      case 'blob': return new Uint8Array(Buffer.from(value.base64, 'base64'))
    }
  }

/**
 * Start a stand-in over the database file `path`.
 *
 * @param path - The embedded database file it serves.
 * @param token - The bearer token it accepts.
 */
export const startTursoStub =
  async (path: string, token = 'stub-token'): Promise<TursoStub> => {
    const db: Database = await connect(path, { experimental: ['views', 'custom_types'] } as never)
    const statements: string[] = []
    const streams = new Map<string, { inTransaction: boolean }>()
    let holder: string | undefined
    let queue: Promise<void> = Promise.resolve()

    /** Run `work` for a stream, waiting while another stream holds an open transaction. */
    const exclusive =
      <T>(baton: string, work: () => Promise<T>): Promise<T> => {
        const run = async (): Promise<T> => {
          while (holder && holder !== baton) await new Promise(resolve => setTimeout(resolve, 2))
          return work()
        }
        const result = queue.then(run, run)
        queue = result.then(() => undefined, () => undefined)
        return result
      }

    const stream =
      (baton: string | null | undefined) => {
        const name = baton && streams.has(baton) ? baton : crypto.randomUUID()
        if (!streams.has(name)) streams.set(name, { inTransaction: false })
        return { name, state: streams.get(name)! }
      }

    /** Track BEGIN, COMMIT and ROLLBACK, as the server's autocommit flag does. */
    const track =
      (name: string, state: { inTransaction: boolean }, sql: string) => {
        for (const part of sql.split(';').map(s => s.trim().toUpperCase()).filter(Boolean)) {
          if (/^BEGIN\b/.test(part)) state.inTransaction = true
          if (/^(COMMIT|END|ROLLBACK)\b/.test(part) && !/^ROLLBACK\s+TO\b/.test(part)) state.inTransaction = false
        }
        holder = state.inTransaction ? name : holder === name ? undefined : holder
      }

    /** Run one statement; rows come back as arrays with their column names. */
    const execute =
      async (name: string, state: { inTransaction: boolean }, stmt: Statement) => {
        statements.push(stmt.sql)
        const prepared = await db.prepare(stmt.sql)
        const args =
          stmt.named_args?.length
            ? Object.fromEntries(stmt.named_args.map(x => [x.name.replace(/^[:@$]/, ''), decode(x.value)]))
            : (stmt.args ?? []).map(decode)
        const bind = (call: (...a: unknown[]) => Promise<unknown>) => Array.isArray(args) ? call(...args) : call(args)
        try {
          if ((prepared as { reader?: boolean }).reader) {
            const cols = (prepared as unknown as { columns: () => { name: string, type?: string }[] }).columns()
            const rows = await bind((...a) => (prepared as unknown as { raw: (on: boolean) => { all: (...a: unknown[]) => Promise<unknown[][]> } }).raw(true).all(...a)) as unknown[][]
            return { cols: cols.map(c => ({ name: c.name, decltype: c.type ?? null })), rows, affected_row_count: 0, last_insert_rowid: null }
          }
          const result = await bind((...a) => prepared.run(...a)) as { changes: number, lastInsertRowid: number | bigint }
          return { cols: [], rows: [], affected_row_count: result.changes, last_insert_rowid: String(result.lastInsertRowid) }
        } finally {
          track(name, state, stmt.sql)
        }
      }

    /** Run batch steps, deciding each condition from the earlier steps. */
    const runSteps =
      async (name: string, state: { inTransaction: boolean }, steps: Step[]) => {
        const outcome: ('ok' | 'error' | 'skipped')[] = []
        const holds =
          (condition: Condition | undefined): boolean => {
            if (!condition) return true
            switch (condition.type) {
              case 'ok': return outcome[condition.step] === 'ok'
              case 'error': return outcome[condition.step] === 'error'
              case 'not': return !holds(condition.cond)
              case 'and': return condition.conds.every(holds)
              case 'or': return condition.conds.some(holds)
              case 'is_autocommit': return !state.inTransaction
            }
          }
        const results: ({ type: 'ok', result: Awaited<ReturnType<typeof execute>> } | { type: 'error', message: string } | { type: 'skipped' })[] = []
        for (const step of steps) {
          if (!holds(step.condition)) { outcome.push('skipped'); results.push({ type: 'skipped' }); continue }
          try {
            results.push({ type: 'ok', result: await execute(name, state, step.stmt) })
            outcome.push('ok')
          } catch (error) {
            results.push({ type: 'error', message: String((error as Error).message ?? error) })
            outcome.push('error')
          }
        }
        return results
      }

    const server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      fetch: async request => {
        if (request.headers.get('authorization') !== `Bearer ${token}`)
          return Response.json({ message: 'Unauthorized: invalid token' }, { status: 401 })
        const url = new URL(request.url)
        const body = await request.json() as { baton?: string | null, batch?: { steps: Step[] }, requests?: { type: string, sql?: string, batch?: { steps: Step[] } }[] }
        const { name, state } = stream(body.baton)

        if (url.pathname === '/v3/cursor') {
          const steps = body.batch?.steps ?? []
          const results = await exclusive(name, () => runSteps(name, state, steps))
          const lines: unknown[] = [{ baton: name, base_url: null }]
          results.forEach((result, step) => {
            if (result.type === 'skipped') return
            if (result.type === 'error') { lines.push({ type: 'step_error', step, error: { message: result.message, code: 'SQLITE_ERROR' } }); return }
            lines.push({ type: 'step_begin', step, cols: result.result.cols })
            for (const row of result.result.rows) lines.push({ type: 'row', row: row.map(encode) })
            lines.push({ type: 'step_end', affected_row_count: result.result.affected_row_count, last_insert_rowid: result.result.last_insert_rowid })
          })
          return new Response(lines.map(line => JSON.stringify(line)).join('\n') + '\n', { headers: { 'content-type': 'text/plain' } })
        }

        if (url.pathname === '/v3/pipeline') {
          const requests = body.requests ?? []
          const results = await exclusive(name, async () => {
            const out: unknown[] = []
            for (const item of requests) {
              try {
                switch (item.type) {
                  case 'sequence':
                    statements.push(item.sql!)
                    try { await db.exec(item.sql!) } finally { track(name, state, item.sql!) }
                    out.push({ type: 'ok', response: { type: 'sequence' } })
                    break
                  case 'get_autocommit':
                    out.push({ type: 'ok', response: { type: 'get_autocommit', is_autocommit: !state.inTransaction } })
                    break
                  case 'close':
                    if (state.inTransaction) { try { await db.exec('ROLLBACK') } catch { /* already over */ } track(name, state, 'ROLLBACK') }
                    streams.delete(name)
                    out.push({ type: 'ok', response: { type: 'close' } })
                    break
                  case 'batch': {
                    const steps = item.batch!.steps
                    const ran = await runSteps(name, state, steps)
                    out.push({ type: 'ok', response: { type: 'batch', result: {
                      step_results: ran.map(r => r.type === 'ok' ? { cols: r.result.cols, rows: r.result.rows.map(row => row.map(encode)), affected_row_count: r.result.affected_row_count, last_insert_rowid: r.result.last_insert_rowid } : null),
                      step_errors: ran.map(r => r.type === 'error' ? { message: r.message, code: 'SQLITE_ERROR' } : null),
                    } } })
                    break
                  }
                  default:
                    out.push({ type: 'error', error: { message: `The stand-in does not implement ${item.type}` } })
                }
              } catch (error) {
                out.push({ type: 'error', error: { message: String((error as Error).message ?? error), code: 'SQLITE_ERROR' } })
              }
            }
            return out
          })
          return Response.json({ baton: streams.has(name) ? name : null, base_url: null, results })
        }

        return Response.json({ message: `No route ${url.pathname}` }, { status: 404 })
      },
    })

    return {
      url: `http://127.0.0.1:${server.port}`,
      token,
      statements,
      stop: async () => {
        server.stop(true)
        await (db as unknown as { close: () => Promise<void> }).close?.()
      },
    }
  }
