//! The database as the server uses it: one connection shared by every
//! request, and transactions that hold it from BEGIN to COMMIT, as
//! `src/server/database.ts` and the drivers behind it.

use std::sync::Arc;

use indexmap::IndexMap;
use srs_query::params::Param;
use srs_store::embedded::Embedded;
use srs_store::remote::Remote;
use srs_store::{Outcome, StoreError, Value};
use tokio::sync::{Mutex, OwnedMutexGuard};

/// A row: column names and values, in order.
pub type Row = IndexMap<String, Value>;

#[derive(Clone)]
enum Conn {
    Embedded(Arc<Embedded>),
    Remote(Arc<Remote>),
}

/// Where a remote database is and the token for it.
#[derive(Clone)]
pub struct RemoteSettings {
    pub url: String,
    pub token: Option<String>,
}

/// A connection, or a transaction on one.
#[derive(Clone)]
pub struct Db {
    conn: Conn,
    /// Held while a statement or a whole transaction runs; `None` inside a transaction.
    gate: Option<Arc<Mutex<()>>>,
    remote: Option<RemoteSettings>,
}

/// A transaction. Dropped without [`Tx::commit`], it rolls back.
pub struct Tx {
    db: Db,
    _guard: Option<OwnedMutexGuard<()>>,
    finished: bool,
}

impl std::ops::Deref for Tx {
    type Target = Db;
    fn deref(&self) -> &Db {
        &self.db
    }
}

impl Db {
    /// The embedded database file at `path`.
    pub async fn embedded(path: &str) -> Result<Self, StoreError> {
        Ok(Self {
            conn: Conn::Embedded(Arc::new(Embedded::open(path).await?)),
            gate: Some(Arc::new(Mutex::new(()))),
            remote: None,
        })
    }

    /// A remote database.
    pub fn remote(settings: RemoteSettings) -> Self {
        Self {
            conn: Conn::Remote(Arc::new(Remote::new(&settings.url, settings.token.clone()))),
            gate: None,
            remote: Some(settings),
        }
    }

    async fn raw(&self, sql: &str, params: Vec<Value>) -> Result<Outcome, StoreError> {
        match &self.conn {
            Conn::Embedded(db) => db.query(sql, params).await,
            Conn::Remote(db) => db.query(sql, params).await,
        }
    }

    /// Run one statement.
    pub async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Outcome, StoreError> {
        let _guard = match &self.gate {
            Some(gate) => Some(gate.lock().await),
            None => None,
        };
        self.raw(sql, params).await
    }

    /// Run SQL that may hold several statements.
    pub async fn exec(&self, sql: &str) -> Result<(), StoreError> {
        let _guard = match &self.gate {
            Some(gate) => Some(gate.lock().await),
            None => None,
        };
        match &self.conn {
            Conn::Embedded(db) => db.exec(sql).await,
            Conn::Remote(db) => db.exec(sql).await,
        }
    }

    /// Every row a statement gives.
    pub async fn all(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Row>, StoreError> {
        let outcome = self.query(sql, params).await?;
        Ok(outcome
            .rows
            .into_iter()
            .map(|values| outcome.columns.iter().cloned().zip(values).collect())
            .collect())
    }

    /// The first row a statement gives.
    pub async fn get(&self, sql: &str, params: Vec<Value>) -> Result<Option<Row>, StoreError> {
        Ok(self.all(sql, params).await?.into_iter().next())
    }

    /// Run a statement for its effect; the number of rows changed.
    pub async fn run(&self, sql: &str, params: Vec<Value>) -> Result<u64, StoreError> {
        Ok(self.query(sql, params).await?.changes)
    }

    /// Begin a transaction. On the embedded database it holds the connection
    /// until it ends; on a remote one it runs on a session of its own.
    pub async fn begin(&self) -> Result<Tx, StoreError> {
        let (db, guard) = match (&self.gate, &self.remote) {
            (Some(gate), _) => {
                let guard = gate.clone().lock_owned().await;
                (
                    Db {
                        conn: self.conn.clone(),
                        gate: None,
                        remote: None,
                    },
                    Some(guard),
                )
            }
            (None, Some(settings)) => {
                let session = Db {
                    conn: Conn::Remote(Arc::new(Remote::new(
                        &settings.url,
                        settings.token.clone(),
                    ))),
                    gate: None,
                    remote: None,
                };
                session.raw("PRAGMA foreign_keys = ON", vec![]).await?;
                (session, None)
            }
            (None, None) => (self.clone(), None),
        };
        db.raw("BEGIN", vec![]).await?;
        Ok(Tx {
            db,
            _guard: guard,
            finished: false,
        })
    }

    /// Close the connection.
    pub async fn close(&self) {
        match &self.conn {
            Conn::Embedded(db) => db.close().await,
            Conn::Remote(db) => {
                let _ = db.close().await;
            }
        }
    }
}

impl Tx {
    /// Commit.
    pub async fn commit(mut self) -> Result<(), StoreError> {
        self.finished = true;
        let result = self.db.raw("COMMIT", vec![]).await;
        if result.is_err() {
            let _ = self.db.raw("ROLLBACK", vec![]).await;
        }
        self.close_session().await;
        result.map(|_| ())
    }

    /// Roll back.
    pub async fn rollback(mut self) {
        self.finished = true;
        let _ = self.db.raw("ROLLBACK", vec![]).await;
        self.close_session().await;
    }

    async fn close_session(&self) {
        if let Conn::Remote(db) = &self.db.conn {
            let _ = db.close().await;
        }
    }
}

impl Drop for Tx {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // Dropped mid-way (an error returned with `?`): roll back before the
        // guard releases the connection.
        let db = self.db.clone();
        let guard = self._guard.take();
        tokio::spawn(async move {
            let _ = db.raw("ROLLBACK", vec![]).await;
            if let Conn::Remote(remote) = &db.conn {
                let _ = remote.close().await;
            }
            drop(guard);
        });
    }
}

/// A query parameter as a database value.
pub fn value(param: Param) -> Value {
    match param {
        Param::Null => Value::Null,
        Param::Integer(i) => Value::Integer(i),
        Param::Real(f) => Value::Real(f),
        Param::Text(s) => Value::Text(s),
        Param::Bytes(b) => Value::Blob(b),
    }
}

/// Query parameters as database values.
pub fn values(params: Vec<Param>) -> Vec<Value> {
    params.into_iter().map(value).collect()
}

/// The text in a column, if it is text.
pub fn text(row: &Row, column: &str) -> Option<String> {
    match row.get(column) {
        Some(Value::Text(s)) => Some(s.clone()),
        _ => None,
    }
}

/// The bytes in a column, if it is a blob.
pub fn blob(row: &Row, column: &str) -> Option<Vec<u8>> {
    match row.get(column) {
        Some(Value::Blob(b)) => Some(b.clone()),
        _ => None,
    }
}

/// A number in a column, as JavaScript's `Number(value)`.
pub fn number(row: &Row, column: &str) -> Option<f64> {
    match row.get(column) {
        Some(Value::Integer(i)) => Some(*i as f64),
        Some(Value::Real(f)) => Some(*f),
        Some(Value::Text(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Whether a column holds SQL NULL or is missing.
pub fn is_null(row: &Row, column: &str) -> bool {
    matches!(row.get(column), None | Some(Value::Null))
}
