/**
 * A stand-in for the Turso CLI, for testing `publish` (spec/publish.test.ts).
 * Run as `bun spec/helpers/fake-turso.ts <args>`, it answers the commands
 * publish uses and keeps each "uploaded" database as a file in
 * `FAKE_TURSO_STATE`.
 *
 * `FAKE_TURSO_FAIL_IMPORTS=<n>` fails the first n imports the way Turso can:
 * the database is created, but empty, and the command reports an error.
 *
 * @module
 */
import { connect } from '@tursodatabase/database'
import { copyFile, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { basename, join } from 'node:path'

const state = process.env.FAKE_TURSO_STATE
if (!state) { console.error('FAKE_TURSO_STATE is not set'); process.exit(2) }
const [group, command, ...args] = process.argv.slice(2)
const file = (name: string) => join(state, `${name}.db`)
const exists = (name: string) => stat(file(name)).then(() => true, () => false)
const fail = (message: string): never => { console.error(message); process.exit(1) }

if (group === 'db' && command === 'list') process.exit(0)

if (group === 'db' && command === 'show') {
  const [name, flag] = args
  if (!name || !await exists(name)) fail(`database ${name} not found`)
  console.log(flag === '--url' ? `libsql://${name}-test.turso.io` : `Name: ${name}`)
  process.exit(0)
}

if (group === 'db' && command === 'shell') {
  const [name, sql] = args
  if (!name || !await exists(name)) fail(`database ${name} not found`)
  const db = await connect(file(name!), { readonly: true })
  try {
    const rows = await (await db.prepare(sql!)).all() as Record<string, unknown>[]
    const columns = Object.keys(rows[0] ?? {})
    console.log(columns.join('  ').toUpperCase())
    for (const row of rows) console.log(columns.map(c => String(row[c])).join('  '))
  } catch (error) {
    fail(String((error as Error).message))
  }
  process.exit(0)
}

if (group === 'db' && command === 'import') {
  const source = args[0]!
  const name = basename(source).replace(/\.db$/, '')
  if (await exists(name)) fail(`database ${name} already exists`)
  const failures = join(state, 'import-failures')
  const done = Number(await readFile(failures, 'utf8').catch(() => '0'))
  await writeFile(failures, String(done + 1))
  if (done < Number(process.env.FAKE_TURSO_FAIL_IMPORTS ?? 0)) {
    // Created, but empty, as a failed upload leaves it.
    const db = await connect(file(name))
    await (db as unknown as { close: () => Promise<void> }).close?.()
    fail('Error: could not create database: initiate multipart upload failed with status code 404')
  }
  await copyFile(source, file(name))
  console.log(`Created database ${name}`)
  process.exit(0)
}

if (group === 'db' && command === 'destroy') {
  const [name] = args
  await rm(file(name!), { force: true })
  await rm(`${file(name!)}-wal`, { force: true })
  console.log(`Destroyed database ${name}`)
  process.exit(0)
}

if (group === 'db' && command === 'tokens' && args[0] === 'create') {
  console.log(`token-for-${args[1]}`)
  process.exit(0)
}

fail(`fake turso: ${process.argv.slice(2).join(' ')} is not supported`)
