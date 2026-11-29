import { connect } from '@tursodatabase/database'

/**
 * Write a small database the way the Turso engine writes one for an app:
 * STRICT tables with Turso's `uuid` column type as keys and foreign keys, and
 * a `jsonb` column, which plain SQLite cannot read.
 *
 * @param file - Where to write it.
 */
export const writeTursoDatabase =
  async (file: string) => {
    const db = await connect(file, { experimental: ['custom_types', 'views'] } as never)
    await db.exec(`
      CREATE TABLE Tag (id uuid PRIMARY KEY DEFAULT (uuid7()), name TEXT NOT NULL UNIQUE) STRICT;
      CREATE TABLE note (Id uuid PRIMARY KEY DEFAULT (uuid7()), body TEXT NOT NULL, tag_id uuid NOT NULL REFERENCES Tag(id) ON DELETE CASCADE, source uuid, links jsonb) STRICT;
      INSERT INTO Tag (id, name) VALUES ('01a1963d-462a-7781-99a0-6245abad7928', 'cisco'), ('01a1963d-462a-7781-99a0-6245abad7929', 'linux');
      INSERT INTO note (Id, body, tag_id, source, links) VALUES
        ('0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c01', 'first', '01a1963d-462a-7781-99a0-6245abad7928', '0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9cff', '[{"url":"https://example.com","n":1.5}]'),
        ('0190f2b8-4d1f-7a3e-9c2b-5e6f7a8b9c02', 'second', '01a1963d-462a-7781-99a0-6245abad7929', NULL, NULL);
    `)
    await (db as unknown as { close: () => Promise<void> | void }).close()
  }
