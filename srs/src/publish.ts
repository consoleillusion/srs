/**
 * `publish`: build a site's database in a local file and upload it to Turso
 * Cloud as a new database (design book, Deployment reference, roadmap v0.7.1).
 *
 * Loading a hosted database row by row over the network is slow and fails
 * when connections drop; building the file here and uploading it whole with
 * `turso db import` does neither. A database that already holds rows is never
 * replaced.
 *
 * @module
 */
import { mkdtemp, rm, stat } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { readdir, readFile } from 'node:fs/promises'

/** What `publish` was asked to do. */
export type PublishOptions =
  { database: string
  , owner: string
  , password: string
  , from?: string
  , data?: string
  , dir?: string
  , file?: string
  , upload?: boolean
  , wait?: number
  }

/** What a run produced: the file, its row counts, and, when uploaded, where it went. */
export type PublishResult = { file: string, rows: Record<string, number>, url?: string, token?: string }

const quote = (name: string) => `"${name.replaceAll('"', '""')}"`

/** The Turso CLI: `turso`, unless SRS_TURSO_CLI names another command. */
const tursoCommand = () => (process.env.SRS_TURSO_CLI ?? 'turso').split(' ')

/** Run the Turso CLI and return its exit code and output. */
const turso =
  async (args: string[], cwd?: string) => {
    const child = Bun.spawn([...tursoCommand(), ...args], { cwd, env: process.env, stdout: 'pipe', stderr: 'pipe', stdin: 'ignore' })
    const [out, err] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
    return { code: await child.exited, out: out.trim(), err: err.trim() }
  }

/** The one number a `turso db shell` query printed, or undefined when it failed. */
const shellNumber =
  async (database: string, sql: string) => {
    const result = await turso(['db', 'shell', database, sql])
    if (result.code !== 0) return undefined
    const numbers = result.out.match(/-?\d+/g)
    return numbers ? Number(numbers[numbers.length - 1]) : undefined
  }

/** A query counting the rows of every table, as one number. */
const totalRowsSql = (tables: string[]) => `SELECT ${tables.map(t => `(SELECT count(*) FROM ${quote(t)})`).join(' + ') || '0'} AS n`

/**
 * Build the database file, check it, and upload it.
 *
 * @param options - See {@link PublishOptions}.
 * @returns The file and its rows, and the URL and token when uploaded.
 */
export const publish =
  async (options: PublishOptions): Promise<PublishResult> => {
    const { readConfig, defaultDir, schemaHash, invocation } = await import('./commands.ts')
    const { loadSchemas } = await import('./db/load-schemas.ts')
    const { applyMigrations } = await import('./db/migrate.ts')
    const { openDatabase } = await import('./db/open.ts')
    const { buildSchema } = await import('./db/build-schema.ts')
    const { createServerApp } = await import('./server/start.ts')
    const { createRowDatabase } = await import('./server/database.ts')
    const { createResourceServerClient, memoryStorage } = await import('./client/index.ts')
    const { copyRows, planImport } = await import('./db/import.ts')
    const { canonicalUuid } = await import('./server/uuid.ts')

    if (!/^[a-z0-9][a-z0-9-]{0,62}$/.test(options.database))
      throw new Error(`"${options.database}" is not a Turso database name: lower-case letters, digits and dashes.`)
    if ((options.from === undefined) === (options.data === undefined))
      throw new Error('Give publish one source: --from <file.db> or --data <folder of JSON:API documents>.')
    if (!process.env.OPAQUE_SERVER_SETUP)
      throw new Error('OPAQUE_SERVER_SETUP is not set. Use the value the deployed site has, or the owner cannot log in there.')
    if (options.password.length < 8) throw new Error('The owner password must be at least 8 characters.')
    const upload = options.upload !== false

    // 1. Before building anything: Turso is reachable, and the name is free or holds an empty database.
    if (upload) {
      if ((await turso(['db', 'list'])).code !== 0)
        throw new Error('The Turso CLI is not installed or not logged in. Install it (https://docs.turso.tech/cli/installation) and run `turso auth login`.')
      if ((await turso(['db', 'show', options.database])).code === 0) {
        const tables = await shellNumber(options.database, "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        if (tables === undefined || tables > 0)
          throw new Error(`The Turso database "${options.database}" already exists and is not empty, so it was not replaced. Choose another name.`)
      }
    }

    // 2. A fresh file with the site's tables.
    const dir = resolve(options.dir ?? defaultDir)
    const config = await readConfig(dir)
    const loaded = await loadSchemas({ schemaDir: config.schemas })
    if (schemaHash(loaded) !== config.schemaHash)
      throw new Error(`The schemas changed since init. Run \`${invocation()} init ${config.schemas.join(' ')}\` again first.`)
    const file = resolve(options.file ?? `${options.database}.db`)
    if (await stat(file).then(() => true, () => false))
      throw new Error(`${file} already exists. Remove it, or give another --file.`)
    const db = await openDatabase(file)
    const rows: Record<string, number> = {}
    const built = buildSchema(loaded)
    try {
      await applyMigrations(db, join(dir, 'migrations'))

      // 3. The owner account, registered with the site's OPAQUE setup so it logs in on the site.
      const previousLimit = process.env.SRS_RATE_LIMIT_PER_MINUTE
      process.env.SRS_RATE_LIMIT_PER_MINUTE = '0'
      const app = await createServerApp({ loaded, db, transport: 'bearer' })
      if (previousLimit === undefined) delete process.env.SRS_RATE_LIMIT_PER_MINUTE
      else process.env.SRS_RATE_LIMIT_PER_MINUTE = previousLimit
      const base = 'http://publish.internal'
      const client = createResourceServerClient({ baseUrl: base, storage: memoryStorage(), fetch: async (input, init) => await app.fetch(input instanceof Request ? new Request(input, init) : new Request(input.toString(), init)) })
      const { userId } = await client.register({ username: options.owner, password: options.password })
      if (!client.isSignedIn) await client.login({ username: options.owner, password: options.password })

      // 4. The rows.
      if (options.from) {
        const counts = await copyRows(resolve(options.from), await planImport(resolve(options.from)), createRowDatabase(db), built.orderedTables, canonicalUuid(userId))
        Object.assign(rows, counts)
      } else {
        const folder = resolve(options.data!)
        const files = (await readdir(folder)).filter(x => x.endsWith('.json')).sort()
        if (files.length === 0) throw new Error(`${folder} holds no .json files.`)
        for (const name of files) {
          const document = JSON.parse(await readFile(join(folder, name), 'utf8')) as { data: { type: string } | { type: string }[] }
          for (const resource of [document.data].flat()) {
            try {
              await client.post(`/${resource.type}`, { data: resource })
            } catch (error) {
              throw new Error(`${name}: ${resource.type} ${(resource as { id?: string }).id ?? ''} was refused: ${(error as Error).message}`)
            }
            rows[resource.type] = (rows[resource.type] ?? 0) + 1
          }
        }
      }
    } catch (error) {
      await (db as unknown as { close: () => Promise<void> }).close?.()
      await rm(file, { force: true })
      await rm(`${file}-wal`, { force: true })
      throw error
    }

    // 5. Checked, and in the form turso db import takes: WAL mode with an empty log.
    const userTables = built.orderedTables.map(x => x.tableName)
    try {
      const integrity = await (await db.prepare('PRAGMA integrity_check')).all() as Record<string, unknown>[]
      if (Object.values(integrity[0] ?? {})[0] !== 'ok') throw new Error(`${file} failed its integrity check: ${JSON.stringify(integrity)}`)
      const broken = await (await db.prepare('PRAGMA foreign_key_check')).all()
      if (broken.length > 0) throw new Error(`${file} has ${broken.length} rows whose foreign key finds no row.`)
      await db.exec('PRAGMA journal_mode = WAL')
      await db.exec('PRAGMA wal_checkpoint(TRUNCATE)')
    } finally {
      await (db as unknown as { close: () => Promise<void> }).close?.()
    }
    const { connect } = await import('@tursodatabase/database')
    const check = await connect(file, { readonly: true })
    const total = Object.values(await (await check.prepare(totalRowsSql(userTables))).get() as Record<string, number>)[0]!
    await (check as unknown as { close: () => Promise<void> }).close?.()
    await rm(`${file}-wal`, { force: true })

    console.log(`Built ${file}: ${Object.entries(rows).map(([t, n]) => `${n} ${t}`).join(', ') || 'no rows'}, owned by ${options.owner}.`)
    if (!upload) return { file, rows }

    // 6. Uploaded under the database's name (turso db import names it after the file), and checked there.
    const staging = await mkdtemp(join(tmpdir(), 'srs-publish-'))
    try {
      const named = join(staging, `${options.database}.db`)
      await Bun.write(named, Bun.file(file))
      for (let attempt = 1; ; attempt++) {
        console.log(`Uploading to Turso as "${options.database}"${attempt > 1 ? ` (attempt ${attempt})` : ''}...`)
        const imported = await turso(['db', 'import', named], staging)
        const found = imported.code === 0 ? await shellNumber(options.database, totalRowsSql(userTables)) : undefined
        if (found === total) break
        const why = imported.code !== 0 ? (imported.err || imported.out) : `it holds ${found ?? 'no'} rows, not ${total}`
        if (attempt >= 3) throw new Error(`The upload failed three times; the last time: ${why}`)
        console.log(`The upload did not complete: ${why}.`)
        // An upload that fails can leave an empty database behind; remove it and wait before trying again.
        if ((await turso(['db', 'show', options.database])).code === 0) {
          if (found !== undefined && found > 0)
            throw new Error(`"${options.database}" now holds ${found} rows, not ${total}; check it with \`turso db shell ${options.database}\`.`)
          await turso(['db', 'destroy', options.database, '--yes'])
        }
        await Bun.sleep((options.wait ?? 60) * 1000)
      }
    } finally {
      await rm(staging, { recursive: true, force: true })
    }

    // 7. Where it is, and a token for it.
    const url = await turso(['db', 'show', options.database, '--url'])
    const token = await turso(['db', 'tokens', 'create', options.database])
    if (url.code !== 0 || token.code !== 0)
      throw new Error(`Uploaded, but reading the URL or making a token failed: ${url.err || token.err}. Run \`turso db show ${options.database} --url\` and \`turso db tokens create ${options.database}\`.`)
    return { file, rows, url: url.out, token: token.out }
  }
