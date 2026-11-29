/**
 * Run the conformance suites (protocol, schema, query, access and HTTP)
 * against a scratch Turso database (design book, roadmap v0.7.0).
 *
 * ```sh
 * SRS_TEST_DATABASE_URL=libsql://… SRS_TEST_DATABASE_TOKEN=… bun run test:remote
 * bun run test:remote --stub    # against a local stand-in speaking Turso's protocol
 * ```
 *
 * The scratch database is emptied before each case. A database that holds
 * anything not created by these tests is refused (spec/helpers/test-database.ts),
 * so a real database named by mistake is left untouched.
 *
 * `--stub` runs the same cases against spec/helpers/turso-stub.ts: it checks the
 * remote code path where Turso Cloud cannot be reached, but not Turso's own
 * SQL engine.
 *
 * @module
 */
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { startTursoStub } from '../spec/helpers/turso-stub.ts'

const stub = process.argv.includes('--stub')
const env: Record<string, string | undefined> = { ...process.env }
let stop = async () => {}

if (stub) {
  const dir = await mkdtemp(join(tmpdir(), 'srs-turso-stub-'))
  const server = await startTursoStub(join(dir, 'scratch.db'))
  env.SRS_TEST_DATABASE_URL = server.url
  env.SRS_TEST_DATABASE_TOKEN = server.token
  stop = async () => {
    console.log(`${server.statements.length} statements reached the stand-in.`)
    await server.stop()
    await rm(dir, { recursive: true, force: true })
  }
  console.log(`Running against a local stand-in for Turso at ${server.url}.`)
} else {
  if (!env.SRS_TEST_DATABASE_URL || !env.SRS_TEST_DATABASE_TOKEN) {
    console.error(
      'Set SRS_TEST_DATABASE_URL and SRS_TEST_DATABASE_TOKEN to a scratch Turso database, used only for tests:\n'
      + '  turso db create srs-test\n'
      + '  turso db show srs-test --url\n'
      + '  turso db tokens create srs-test\n'
      + 'or run `bun run test:remote --stub` to use a local stand-in.')
    process.exit(2)
  }
  console.log(`Running against ${env.SRS_TEST_DATABASE_URL}. It is emptied before each case.`)
}

// Every case reaches the database over the network, so allow each one minutes, not seconds.
const child = Bun.spawn(['bun', 'test', '--timeout', '300000', 'spec/conformance.test.ts'], { env, stdout: 'inherit', stderr: 'inherit' })
const code = await child.exited
await stop()
process.exit(code)
