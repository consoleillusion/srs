//! Backups and restore of the embedded database, as `src/db/backup.ts`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::db::Db;
use crate::metrics::Metrics;

const PREFIX: &str = "srs-";
const SUFFIX: &str = ".db";

/// When and where scheduled backups go.
pub struct Schedule {
    pub dir: PathBuf,
    pub interval_ms: f64,
    pub keep: usize,
}

fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn remove_logs(path: &Path) {
    let text = path.display().to_string();
    let _ = fs::remove_file(format!("{text}-wal"));
    let _ = fs::remove_file(format!("{text}-shm"));
}

/// `verifyDatabase`: the file passes the integrity check and has a user table.
pub async fn verify_database(path: &Path) -> Result<(), String> {
    fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let db = Db::embedded(&path.display().to_string())
        .await
        .map_err(|e| e.message)?;
    let result = async {
        let check = db
            .query("PRAGMA integrity_check", vec![])
            .await
            .map_err(|e| e.message)?;
        let ok = check.rows.len() == 1
            && matches!(check.rows[0].first(), Some(srs_store::Value::Text(t)) if t == "ok");
        if !ok {
            return Err(format!("{} failed the integrity check", path.display()));
        }
        let user = db
            .get(
                "SELECT 1 AS found FROM sqlite_master WHERE type = 'table' AND name = 'user'",
                vec![],
            )
            .await
            .map_err(|e| e.message)?;
        if user.is_none() {
            return Err(format!(
                "{} is not an SRS database (it has no user table)",
                path.display()
            ));
        }
        Ok(())
    }
    .await;
    db.close().await;
    remove_logs(path);
    result
}

/// `backupName`.
pub fn backup_name(millis: i64) -> String {
    format!(
        "{PREFIX}{}{SUFFIX}",
        crate::util::iso(millis).replace(':', "-")
    )
}

/// `backupDatabase`: a verified copy of the live database at `target`.
pub async fn backup_database(db: &Db, target: &Path) -> Result<(), String> {
    let final_path = absolute(target);
    if final_path.exists() {
        return Err(format!(
            "{} already exists; backups never overwrite a file",
            final_path.display()
        ));
    }
    let partial = PathBuf::from(format!("{}.partial", final_path.display()));
    let _ = fs::remove_file(&partial);
    let result = async {
        db.exec(&format!(
            "VACUUM INTO {}",
            literal(&partial.display().to_string())
        ))
        .await
        .map_err(|e| e.message)?;
        verify_database(&partial).await?;
        fs::rename(&partial, &final_path).map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(&partial);
        remove_logs(&partial);
    }
    result
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}

/// `listBackups`: newest first.
pub fn list_backups(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|x| x.ok())
                .map(|x| x.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.retain(|x| x.starts_with(PREFIX) && x.ends_with(SUFFIX));
    names.sort();
    names.reverse();
    names
}

/// `pruneBackups`.
pub fn prune_backups(dir: &Path, keep: usize) {
    for name in list_backups(dir).into_iter().skip(keep.max(1)) {
        let _ = fs::remove_file(dir.join(name));
    }
}

/// `restoreDatabase`.
pub async fn restore_database(source: &Path, target: &Path, force: bool) -> Result<(), String> {
    verify_database(source).await?;
    let final_path = absolute(target);
    if !force && final_path.exists() {
        return Err(format!(
            "{} already exists; pass --force to replace it",
            final_path.display()
        ));
    }
    let staged = PathBuf::from(format!("{}.restoring", final_path.display()));
    fs::copy(source, &staged).map_err(|e| e.to_string())?;
    let result = async {
        verify_database(&staged).await?;
        remove_logs(&final_path);
        fs::rename(&staged, &final_path).map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(&staged);
    }
    result
}

/// `startBackupSchedule`: take a backup now if the newest is too old, then one every interval.
pub async fn start_schedule(
    db: Db,
    schedule: Schedule,
    metrics: Option<Arc<Metrics>>,
) -> Result<tokio::task::JoinHandle<()>, String> {
    if !schedule.interval_ms.is_finite() || schedule.interval_ms < 60_000.0 {
        return Err("SRS_BACKUP_INTERVAL_HOURS must be a number of hours of at least 1/60".into());
    }
    if schedule.keep < 1 {
        return Err("SRS_BACKUP_KEEP must be a whole number of at least 1".into());
    }
    fs::create_dir_all(&schedule.dir).map_err(|e| format!("{}: {e}", schedule.dir.display()))?;
    let run = {
        let dir = schedule.dir.clone();
        let keep = schedule.keep;
        move |db: Db, metrics: Option<Arc<Metrics>>| {
            let dir = dir.clone();
            async move {
                let target = dir.join(backup_name(crate::util::now()));
                match backup_database(&db, &target).await {
                    Ok(()) => {
                        prune_backups(&dir, keep);
                        if let Some(metrics) = &metrics {
                            metrics.backup(crate::util::now());
                        }
                        println!(
                            "{}",
                            json!({ "event": "backup", "file": target.display().to_string() })
                        );
                    }
                    Err(error) => eprintln!(
                        "{}",
                        json!({ "event": "backup_failed", "error": format!("Error: {error}") })
                    ),
                }
            }
        }
    };
    let newest = list_backups(&schedule.dir).into_iter().next();
    let age = newest
        .and_then(|name| fs::metadata(schedule.dir.join(name)).ok())
        .and_then(|meta| meta.modified().ok())
        .and_then(|modified| modified.elapsed().ok())
        .map_or(f64::INFINITY, |elapsed| elapsed.as_millis() as f64);
    if age >= schedule.interval_ms {
        run(db.clone(), metrics.clone()).await;
    }
    let interval = Duration::from_millis(schedule.interval_ms as u64);
    Ok(tokio::spawn(async move {
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
        loop {
            ticker.tick().await;
            run(db.clone(), metrics.clone()).await;
        }
    }))
}
