use super::{Check, Device, Inventory, Status};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use rusterm_i18n as tr;
use std::{
    collections::HashSet,
    fs::File,
    path::PathBuf,
    time::{Duration, SystemTime},
};

#[derive(Debug)]
pub enum Conflict {
    Busy,
    Stale,
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => tr::device_history_busy(),
            Self::Stale => tr::device_history_stale(),
        })
    }
}

impl std::error::Error for Conflict {}

#[derive(Clone)]
pub struct History(pub(crate) PathBuf);

#[derive(Clone)]
pub struct Row {
    pub device: Device,
    pub status: Status,
    pub updated: Option<SystemTime>,
}

pub struct Snapshot {
    pub rows: Vec<Row>,
    pub revision: Option<String>,
}

pub(super) struct Journal {
    db: Connection,
    _lock: File,
}

impl History {
    fn open(&self) -> Result<Journal> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.0.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(Conflict::Busy.into()),
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        let db = Connection::open(&self.0)?;
        db.pragma_update(None, "trusted_schema", false)?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS last_run (
            id INTEGER PRIMARY KEY CHECK(id=1), revision TEXT NOT NULL
        ) STRICT;
        CREATE TABLE IF NOT EXISTS devices (
            slot INTEGER PRIMARY KEY CHECK(slot BETWEEN 0 AND 4999),
            ip TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
            status TEXT NOT NULL, updated INTEGER
        ) STRICT;",
        )?;
        Ok(Journal { db, _lock: lock })
    }

    pub fn last(&self) -> Result<Option<Snapshot>> {
        if !self.0.try_exists()? {
            return Ok(None);
        }
        let journal = self.open()?;
        let Some(revision) = journal.revision()? else {
            return Ok(None);
        };
        let mut stmt = journal
            .db
            .prepare("SELECT slot,ip,name,status,updated FROM devices ORDER BY slot LIMIT 5001")?;
        let mut query = stmt.query([])?;
        let mut rows = Vec::new();
        let mut inventory = Inventory::default();
        while let Some(row) = query.next()? {
            let i = rows.len();
            ensure!(
                i < 5000 && row.get::<_, i64>(0)? == i64::try_from(i)?,
                tr::device_history_error()
            );
            let ip: String = row.get(1)?;
            let name: String = row.get(2)?;
            inventory.push(i + 1, &ip, &name)?;
            let device = inventory
                .devices
                .pop()
                .context(tr::device_history_error())?;
            let status = serde_json::from_str::<Status>(&row.get::<_, String>(3)?)?;
            let updated = row
                .get::<_, Option<i64>>(4)?
                .map(|s| {
                    SystemTime::UNIX_EPOCH
                        .checked_add(Duration::from_secs(u64::try_from(s)?))
                        .context(tr::device_history_error())
                })
                .transpose()?;
            rows.push(Row {
                device,
                status: match status {
                    Status::Connecting => Status::Pending,
                    Status::Executing(n) => Status::Uncertain(n),
                    s => s,
                },
                updated: if status == Status::Connecting {
                    None
                } else {
                    updated
                },
            });
        }
        ensure!(!rows.is_empty(), tr::device_history_error());
        Ok(Some(Snapshot {
            rows,
            revision: Some(revision),
        }))
    }

    pub(super) fn begin(&self, snapshot: Snapshot) -> Result<(Journal, String)> {
        let mut journal = self.open()?;
        if let Some(revision) = snapshot.revision {
            ensure!(
                journal.revision()?.as_ref() == Some(&revision),
                Conflict::Stale
            );
        }
        let revision = uuid::Uuid::new_v4().to_string();
        ensure!(
            (1..=5000).contains(&snapshot.rows.len()),
            tr::device_history_error()
        );
        let tx = journal.db.transaction()?;
        tx.execute("DELETE FROM devices", [])?;
        tx.execute("INSERT OR REPLACE INTO last_run VALUES(1,?1)", [&revision])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO devices(slot,ip,name,status,updated) VALUES(?1,?2,?3,?4,?5)",
            )?;
            let mut inventory = Inventory::default();
            for (slot, row) in snapshot.rows.into_iter().enumerate() {
                let ip = row.device.ip.to_string();
                inventory.push(slot + 1, &ip, &row.device.name)?;
                let updated = row
                    .updated
                    .map(|t| {
                        t.duration_since(SystemTime::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                    })
                    .transpose()?;
                stmt.execute(params![
                    i64::try_from(slot)?,
                    ip,
                    row.device.name,
                    serde_json::to_string(&row.status)?,
                    updated.map(i64::try_from).transpose()?
                ])?;
            }
        }
        tx.commit()?;
        Ok((journal, revision))
    }
}

impl Snapshot {
    pub(super) fn validate(&self, jobs: &[Check]) -> Result<()> {
        let mut seen = HashSet::new();
        ensure!(!jobs.is_empty(), tr::no_eligible_devices());
        for job in jobs {
            let row = self
                .rows
                .get(job.index)
                .context(tr::device_history_error())?;
            ensure!(
                row.status.eligible()
                    && seen.insert(job.index)
                    && row.device.ip.to_string() == job.profile.host,
                tr::device_history_error()
            );
        }
        Ok(())
    }
}

impl Journal {
    fn revision(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT revision FROM last_run WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?)
    }

    pub(super) fn record(&self, index: usize, status: Status) -> Result<()> {
        let n = self.db.execute(
            "UPDATE devices SET status=?1, updated=unixepoch() WHERE slot=?2",
            params![serde_json::to_string(&status)?, i64::try_from(index)?],
        )?;
        ensure!(n == 1, tr::device_history_error());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Status::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            revision: None,
            rows: (1..=4)
                .map(|i| Row {
                    device: Device {
                        ip: format!("192.0.2.{i}").parse().unwrap(),
                        name: format!("Узел {i}"),
                    },
                    status: Pending,
                    updated: None,
                })
                .collect(),
        }
    }

    #[test]
    fn restart_preserves_completed_rows_and_keeps_interrupted_commands_out_of_the_queue()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("devices.sqlite3");
        let history = History(path.clone());
        assert!(history.last()?.is_none());
        let (journal, revision) = history.begin(snapshot())?;
        let busy = history.begin(snapshot()).err().unwrap();
        assert!(matches!(
            busy.downcast_ref::<Conflict>(),
            Some(Conflict::Busy)
        ));
        assert!(history.last().is_err());
        journal.record(0, Checked)?;
        journal.record(1, Executing(3))?;
        journal.record(2, Connecting)?;
        journal.record(3, Offline)?;
        drop(journal);
        let reopened = History(path);
        let last = reopened.last()?.unwrap();
        assert_eq!(last.revision.as_ref(), Some(&revision));
        assert_eq!(
            last.rows.iter().map(|r| r.status).collect::<Vec<_>>(),
            [Checked, Uncertain(3), Pending, Offline]
        );
        assert!(!last.rows[1].status.eligible());
        assert!(last.rows[0].updated.is_some() && last.rows[2].updated.is_none());
        assert_eq!(last.rows[1].device.name, "Узел 2");
        let stale = history.last()?.unwrap();
        let (next, second_id) = history.begin(last)?;
        assert_ne!(second_id, revision);
        drop(next);
        let stale = history.begin(stale).err().unwrap();
        assert!(matches!(
            stale.downcast_ref::<Conflict>(),
            Some(Conflict::Stale)
        ));
        let mut broken = snapshot();
        broken.rows[2].device.name.clear();
        assert!(history.begin(broken).is_err());
        assert_eq!(history.last()?.unwrap().rows[1].status, Uncertain(3));
        Ok(())
    }

    #[tokio::test]
    async fn journal_failure_stops_progress_before_dispatch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let history = History(dir.path().join("devices.sqlite3"));
        let (journal, _) = history.begin(snapshot())?;
        journal.db.pragma_update(None, "query_only", true)?;
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let mut progress = super::super::Progress {
            updates: &tx,
            journal: Some(journal),
        };
        assert!(progress.send(0, Executing(1)).await.is_err());
        assert!(rx.try_recv().is_err());
        assert_eq!(history.last()?.unwrap().rows[0].status, Pending);
        Ok(())
    }
}
