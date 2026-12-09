//! The embedded database: a Turso file opened as `src/db/open.ts` opens it,
//! with views, custom types, encryption and vacuum enabled and foreign keys on.

use tokio::sync::Mutex;
use turso::{Builder, Connection, Database, Value};

use crate::{Outcome, Result, StoreError};

fn fail(context: &str) -> impl Fn(turso::Error) -> StoreError + '_ {
    move |error| StoreError::new(format!("{context}: {error}"))
}

/// The 1-based index in "bind index N is out of bounds".
fn out_of_bounds(message: &str) -> Option<usize> {
    let rest = message.split("bind index ").nth(1)?;
    let index = rest.split(' ').next()?;
    rest.contains("out of bounds").then(|| index.parse().ok())?
}

/// An open embedded database with its one connection.
pub struct Embedded {
    _database: Database,
    connection: Mutex<Option<Connection>>,
}

impl Embedded {
    /// Open (or create) the database file at `path`; `:memory:` is an in-memory database.
    pub async fn open(path: &str) -> Result<Self> {
        Self::open_with(path, false).await
    }

    /// Open an existing database file without changing it.
    pub async fn open_read_only(path: &str) -> Result<Self> {
        Self::open_with(path, true).await
    }

    async fn open_with(path: &str, read_only: bool) -> Result<Self> {
        let database = Builder::new_local(path)
            .experimental_custom_types(true)
            .experimental_encryption(true)
            .experimental_vacuum(true)
            .read_only(read_only)
            .build()
            .await
            .map_err(fail("open failed"))?;
        let connection = database.connect().map_err(fail("connect failed"))?;
        connection
            .execute("PRAGMA foreign_keys = ON", ())
            .await
            .map_err(fail("step failed"))?;
        Ok(Self {
            _database: database,
            connection: Mutex::new(Some(connection)),
        })
    }

    /// Run SQL that may hold several statements, returning nothing.
    pub async fn exec(&self, sql: &str) -> Result<()> {
        let guard = self.connection.lock().await;
        let connection = guard
            .as_ref()
            .ok_or_else(|| StoreError::new("The database connection is not open"))?;
        match connection.execute_batch(sql).await {
            Ok(()) => Ok(()),
            // A statement that returns rows, such as `PRAGMA journal_mode = WAL`:
            // run it as a query and discard the rows, as the JavaScript `exec` does.
            Err(error)
                if error
                    .to_string()
                    .contains("unexpected row during execution") =>
            {
                let mut statement = connection
                    .prepare(sql)
                    .await
                    .map_err(fail("prepare failed"))?;
                let mut rows = statement.query(()).await.map_err(fail("step failed"))?;
                while rows.next().await.map_err(fail("step failed"))?.is_some() {}
                Ok(())
            }
            Err(error) => Err(fail("failed to consume stmt")(error)),
        }
    }

    /// Run one statement with positional parameters, reading every row it gives.
    pub async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Outcome> {
        let guard = self.connection.lock().await;
        let connection = guard
            .as_ref()
            .ok_or_else(|| StoreError::new("The database connection is not open"))?;
        let mut statement = connection
            .prepare_cached(sql)
            .await
            .map_err(fail("prepare failed"))?;
        let columns = statement.column_names();
        // The engine may drop placeholders it optimises away (`x = ? AND (0)`);
        // binding stops before anything runs, so bind only the ones it kept, as
        // the JavaScript driver does.
        let mut params = params;
        let mut rows = loop {
            match statement.query(params.clone()).await {
                Ok(rows) => break rows,
                Err(error) => match out_of_bounds(&error.to_string()) {
                    Some(index) if index >= 1 && index <= params.len() => {
                        params.truncate(index - 1)
                    }
                    _ => return Err(fail("step failed")(error)),
                },
            }
        };
        let mut out = Vec::new();
        while let Some(row) = rows.next().await.map_err(fail("step failed"))? {
            out.push(
                (0..columns.len())
                    .map(|i| row.get_value(i).unwrap_or(Value::Null))
                    .collect(),
            );
        }
        drop(rows);
        Ok(Outcome {
            columns,
            rows: out,
            changes: statement.n_change(),
            last_insert_rowid: connection.last_insert_rowid(),
        })
    }

    /// Close the connection; later calls fail.
    pub async fn close(&self) {
        self.connection.lock().await.take();
    }
}
