/**
 * The scratch-database guard, checked in a process of its own: other test
 * files replace the Turso driver module for the whole test run
 * (spec/serverless.test.ts), so spec/test-database.test.ts runs this file
 * with `bun` to talk to a real stand-in server. Prints one JSON line.
 *
 * @module
 */
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { openRemote } from '../../src/db/remote.ts'
import { emptyScratch, NotScratchError, SCRATCH_MARKER } from '../helpers/test-database.ts'
import { startTursoStub } from '../helpers/turso-stub.ts'

const dir = await mkdtemp(join(tmpdir(), 'srs-scratch-'))
const stub = await startTursoStub(join(dir, 'db'))
const settings = { url: stub.url, authToken: stub.token }
const sql = async (text: string) => { const c = openRemote(settings); await c.exec(text); await c.close() }
const names = async () => {
  const c = openRemote(settings)
  const rows = await c.all("SELECT name FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY name") as { name: string }[]
  await c.close()
  return rows.map(x => x.name)
}
try {
  await sql("CREATE TABLE customer (id integer primary key, name text); INSERT INTO customer (name) VALUES ('kept')")
  const refused = await emptyScratch(settings).then(() => false, error => error instanceof NotScratchError)
  const keptAfterRefusal = await names()
  await sql('DROP TABLE customer')
  await emptyScratch(settings)
  const markedWhenEmpty = await names()
  await sql(
    'CREATE TABLE parent (id integer primary key); CREATE TABLE child (id integer primary key, parent_id integer REFERENCES parent(id));'
    + ' CREATE INDEX child_parent ON child (parent_id); CREATE VIEW child_view AS SELECT * FROM child;'
    + ' CREATE TRIGGER child_touch AFTER INSERT ON child BEGIN SELECT 1; END; INSERT INTO parent VALUES (1); INSERT INTO child VALUES (1, 1)')
  await emptyScratch(settings)
  console.log(JSON.stringify({ refused, keptAfterRefusal, markedWhenEmpty, emptiedToMark: await names(), marker: SCRATCH_MARKER }))
} finally {
  await stub.stop()
  await rm(dir, { recursive: true, force: true })
}
process.exit(0)
