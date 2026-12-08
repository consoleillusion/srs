import { connect } from '@tursodatabase/database'
import type { DatabaseOpts } from '@tursodatabase/database-common'
import { openNativeDatabase, storeEngine } from '../native/store.ts'

const options: DatabaseOpts =
  { experimental: ['views', 'custom_types', 'encryption', 'vacuum'] }

/** The opened database connection. */
export type Database = Awaited<ReturnType<typeof connect>>

/**
 * Open the database file with foreign keys enforced: through the JavaScript
 * driver, or through Rust when `SRS_IMPL_STORE=rust`. Either way the result
 * is used through `prepare`, `exec`, `close` and `transactionAsync` only.
 */
export const openDatabase =
  async (path = process.env.DB_PATH ?? '.db'): Promise<Database> => {
    if (storeEngine === 'rust') return await openNativeDatabase(path) as unknown as Database
    const db = await connect(path, options)
    await db.exec('PRAGMA foreign_keys = ON')
    return db
  }
