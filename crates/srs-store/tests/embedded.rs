//! The embedded store gives values back as it was given them, binds only the
//! placeholders a statement keeps, and reports the engine's errors.

use srs_store::embedded::Embedded;
use srs_store::Value;

#[tokio::test]
async fn values_round_trip() {
    let db = Embedded::open(":memory:").await.unwrap();
    db.exec("CREATE TABLE t (a, b text, c integer, d real, e blob)")
        .await
        .unwrap();
    let inserted = db
        .query(
            "INSERT INTO t VALUES (?, ?, ?, ?, ?)",
            vec![
                Value::Integer(3),
                Value::Text("x".into()),
                Value::Real(3.5),
                Value::Integer(2),
                Value::Blob(vec![1, 2]),
            ],
        )
        .await
        .unwrap();
    assert_eq!((inserted.changes, inserted.last_insert_rowid), (1, 1));
    let read = db
        .query("SELECT a, b, c, d, e, typeof(d) AS td FROM t", vec![])
        .await
        .unwrap();
    assert_eq!(read.columns, ["a", "b", "c", "d", "e", "td"]);
    assert_eq!(
        read.rows,
        vec![vec![
            Value::Integer(3),
            Value::Text("x".into()),
            Value::Real(3.5),
            Value::Real(2.0),
            Value::Blob(vec![1, 2]),
            Value::Text("real".into())
        ]]
    );
}

#[tokio::test]
async fn binds_only_the_placeholders_a_statement_keeps() {
    let db = Embedded::open(":memory:").await.unwrap();
    db.exec("CREATE TABLE t (id integer primary key)")
        .await
        .unwrap();
    let read = db
        .query(
            "SELECT 1 AS found FROM t WHERE id = ? AND (0)",
            vec![Value::Integer(1)],
        )
        .await
        .unwrap();
    assert!(read.rows.is_empty());
}

#[tokio::test]
async fn reports_constraint_errors_and_refuses_use_after_close() {
    let db = Embedded::open(":memory:").await.unwrap();
    db.exec("CREATE TABLE u (v text unique)").await.unwrap();
    db.query("INSERT INTO u VALUES (?)", vec![Value::Text("a".into())])
        .await
        .unwrap();
    let error = db
        .query("INSERT INTO u VALUES (?)", vec![Value::Text("a".into())])
        .await
        .unwrap_err();
    assert!(
        error.message.contains("UNIQUE constraint failed"),
        "{}",
        error.message
    );
    let returned = db
        .query(
            "INSERT INTO u VALUES (?) RETURNING v",
            vec![Value::Text("b".into())],
        )
        .await
        .unwrap();
    assert_eq!(returned.rows, vec![vec![Value::Text("b".into())]]);
    db.close().await;
    assert!(db.query("SELECT 1", vec![]).await.is_err());
}

#[tokio::test]
async fn foreign_keys_are_on() {
    let db = Embedded::open(":memory:").await.unwrap();
    db.exec("CREATE TABLE p (id integer primary key); CREATE TABLE c (p integer REFERENCES p(id))")
        .await
        .unwrap();
    let error = db
        .query("INSERT INTO c VALUES (?)", vec![Value::Integer(9)])
        .await
        .unwrap_err();
    assert!(
        error.message.contains("FOREIGN KEY constraint failed"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn exec_discards_rows_a_statement_returns() {
    let path = std::env::temp_dir().join(format!("srs-store-{}.db", std::process::id()));
    let db = Embedded::open(path.to_str().unwrap()).await.unwrap();
    db.exec("PRAGMA journal_mode = WAL").await.unwrap();
    db.exec("CREATE TABLE t (a); INSERT INTO t VALUES (1)")
        .await
        .unwrap();
    assert_eq!(
        db.query("SELECT a FROM t", vec![]).await.unwrap().rows,
        vec![vec![Value::Integer(1)]]
    );
    db.close().await;
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}
