/**
 * Where the conformance suites put their data: a fresh embedded database by
 * default, or the scratch Turso database named by `SRS_TEST_DATABASE_URL` and
 * `SRS_TEST_DATABASE_TOKEN` (`bun run test:remote`, design book, roadmap
 * v0.7.0).
 *
 * The scratch database is emptied before each case. It is marked as scratch by
 * a table, {@link SCRATCH_MARKER}, that only this helper creates: a database
 * that holds anything without that mark is refused, so pointing the settings
 * at a real database cannot empty it.
 *
 * @module
 */
import { connect } from '@tursodatabase/database'
import type { MigrationConnection } from '../../src/db/migrate.ts'
import { createRemoteRowDatabase, migrationConnection, openRemote, type RemoteSettings } from '../../src/db/remote.ts'
import { createRowDatabase, type RowDatabase } from '../../src/server/database.ts'

/** The table that marks a database as scratch, safe to empty. */
export const SCRATCH_MARKER = '_srs_test_scratch'

/** The scratch Turso database, when the suites run against one. */
export const scratchSettings: RemoteSettings | undefined =
  process.env.SRS_TEST_DATABASE_URL
    ? { url: process.env.SRS_TEST_DATABASE_URL, authToken: process.env.SRS_TEST_DATABASE_TOKEN }
    : undefined

/** Thrown when the scratch settings name a database that is not marked as scratch. */
export class NotScratchError extends Error {}

const quote = (name: string) => `"${name.replaceAll('"', '""')}"`

/**
 * Empty the scratch database: drop every trigger, view, index and table except
 * the marker. A database with no objects is marked and used; one with objects
 * but no marker is refused.
 *
 * @param settings - The scratch database.
 */
export const emptyScratch =
  async (settings: RemoteSettings) => {
    const connection = openRemote(settings)
    try {
      const objects =
        await connection.all("SELECT type, name FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'") as { type: string, name: string }[]
      if (objects.length > 0 && !objects.some(x => x.name === SCRATCH_MARKER))
        throw new NotScratchError(
          `${settings.url} holds ${objects.length} tables, views or triggers and is not marked as a scratch database, so it was not emptied. `
          + 'SRS_TEST_DATABASE_URL must name an empty database, used only for tests.')
      const order = ['trigger', 'view', 'index', 'table']
      const drops =
        objects
          .filter(x => x.name !== SCRATCH_MARKER && order.includes(x.type))
          .sort((a, b) => order.indexOf(a.type) - order.indexOf(b.type))
          .map(x => `DROP ${x.type.toUpperCase()} IF EXISTS ${quote(x.name)}`)
      await connection.exec(
        ['PRAGMA foreign_keys = OFF', ...drops, `CREATE TABLE IF NOT EXISTS ${SCRATCH_MARKER} (created_at text)`, 'PRAGMA foreign_keys = ON'].join(';\n'))
    } finally {
      await connection.close().catch(() => undefined)
    }
  }

/** A fresh database for one case: what migrations write through and what rows are read and written through. */
export type CaseDatabase = { migrations: MigrationConnection, rows: RowDatabase, close: () => Promise<void> }

/** A fresh, empty database for one case: an in-memory one, or the emptied scratch database. */
export const caseDatabase =
  async (): Promise<CaseDatabase> => {
    if (scratchSettings) {
      await emptyScratch(scratchSettings)
      const connection = openRemote(scratchSettings)
      return { migrations: migrationConnection(connection), rows: createRemoteRowDatabase(scratchSettings), close: () => connection.close().catch(() => undefined) }
    }
    const connection = await connect(':memory:', { experimental: ['views', 'custom_types', 'encryption', 'vacuum'] })
    await connection.exec('PRAGMA foreign_keys = ON')
    return { migrations: connection, rows: createRowDatabase(connection), close: async () => connection.close() }
  }

/**
 * The settings that point a server process at a fresh database for one case:
 * `DB_PATH` for an embedded file, or the emptied scratch database.
 *
 * @param file - The embedded file to use when no scratch database is set.
 */
export const caseServerEnvironment =
  async (file: string): Promise<Record<string, string>> => {
    if (!scratchSettings) return { DB_PATH: file }
    await emptyScratch(scratchSettings)
    return { SRS_DATABASE_URL: scratchSettings.url, SRS_DATABASE_TOKEN: scratchSettings.authToken ?? '' }
  }
