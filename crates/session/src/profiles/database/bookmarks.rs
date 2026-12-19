use super::ProfileWriter;
use crate::{Hop, Profile};
use anyhow::{Result, ensure};
use rusqlite::{TransactionBehavior, params};
use rusterm_i18n as tr;
use std::path::Path;

const LIMIT: usize = 512;

#[derive(Clone, serde::Serialize)]
pub enum Owner {
    Computer,
    Remote {
        account: Hop,
        via: Vec<Hop>,
        fingerprint: String,
    },
}

impl Owner {
    pub fn remote(profile: &Profile, via: &[Hop], fingerprint: &str) -> Self {
        Self::Remote {
            account: Hop::from(profile),
            via: via.to_vec(),
            fingerprint: fingerprint.into(),
        }
    }

    fn validate(&self, path: &str) -> Result<()> {
        let absolute = match self {
            Self::Computer => rusterm_sftp_engine::local::absolute(Path::new(path)),
            Self::Remote { fingerprint, .. } => !fingerprint.is_empty() && path.starts_with('/'),
        };
        ensure!(
            absolute
                && path.len() <= 4096
                && !path.chars().any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
            tr::bookmark_invalid()
        );
        Ok(())
    }
}

pub enum Change {
    Load,
    Add(String),
    Remove(String),
}

impl ProfileWriter {
    pub fn bookmarks(&mut self, owner: Owner, change: Change) -> Result<Vec<String>> {
        let key = serde_json::to_string(&owner)?;
        let read = matches!(change, Change::Load);
        let tx = self.db.transaction_with_behavior(if read {
            TransactionBehavior::Deferred
        } else {
            TransactionBehavior::Immediate
        })?;
        // Older profile databases need no migration until the first bookmark is saved.
        if matches!(change,Change::Add(_)){
            tx.execute_batch("CREATE TABLE IF NOT EXISTS folder_bookmarks (
                owner TEXT NOT NULL, path TEXT NOT NULL,
                PRIMARY KEY(owner, path)
            ) STRICT, WITHOUT ROWID;")?;
        }else if !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='folder_bookmarks')",[],|row| row.get::<_,bool>(0))? {
            return Ok(vec![]);
        }
        match change {
            Change::Load => {}
            Change::Add(path) => {
                owner.validate(&path)?;
                tx.execute("INSERT INTO folder_bookmarks(owner,path) VALUES (?1,?2) ON CONFLICT DO NOTHING",params![key,path])?;
            }
            Change::Remove(path) => {
                tx.execute(
                    "DELETE FROM folder_bookmarks WHERE owner=?1 AND path=?2",
                    params![key, path],
                )?;
            }
        }
        let paths = tx
            .prepare("SELECT path FROM folder_bookmarks WHERE owner=?1 ORDER BY path LIMIT ?2")?
            .query_map(params![key, LIMIT as i64 + 1], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(paths.len() <= LIMIT, tr::bookmark_full());
        for path in &paths {
            owner.validate(path)?;
        }
        tx.commit()?;
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profiles;
    use Change::*;
    #[test]
    fn folders_survive_reopening_and_stay_with_the_verified_account() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            Profiles::open_with_store(dir.path(), None)
                .unwrap()
                .writer
                .unwrap()
        };
        let mut writer = open();
        let profile = Profile {
            host: "Node".into(),
            port: 22,
            user: "ops".into(),
            key: None,
        };
        let owner = Owner::remote(&profile, &[], "key");
        assert!(writer.bookmarks(owner.clone(), Load).unwrap().is_empty());
        for invalid in ["relative", "/tmp\nname"] {
            assert!(
                writer
                    .bookmarks(owner.clone(), Add(invalid.into()))
                    .is_err()
            );
        }
        let local = dir.path().to_str().unwrap().to_string();
        writer
            .bookmarks(Owner::Computer, Add(local.clone()))
            .unwrap();
        for _ in 0..2 {
            assert_eq!(
                writer
                    .bookmarks(owner.clone(), Add("/srv/Сайт".into()))
                    .unwrap(),
                ["/srv/Сайт"]
            );
        }
        drop(writer);
        let mut writer = open();
        assert_eq!(writer.bookmarks(Owner::Computer, Load).unwrap(), [local]);
        let proxy = Hop {
            host: "outer".into(),
            user: "ops".into(),
            port: 22,
        };
        for other in [
            Owner::remote(&profile, &[], "changed"),
            Owner::remote(&profile, &[proxy], "key"),
            Owner::remote(
                &Profile {
                    user: "test".into(),
                    ..profile.clone()
                },
                &[],
                "key",
            ),
            Owner::remote(
                &Profile {
                    port: 2222,
                    ..profile.clone()
                },
                &[],
                "key",
            ),
            Owner::remote(
                &Profile {
                    host: "node2".into(),
                    ..profile.clone()
                },
                &[],
                "key",
            ),
        ] {
            assert!(
                writer
                    .bookmarks(other, Remove("/srv/Сайт".into()))
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(
            writer.bookmarks(owner.clone(), Load).unwrap(),
            ["/srv/Сайт"]
        );
        assert!(
            writer
                .bookmarks(owner, Remove("/srv/Сайт".into()))
                .unwrap()
                .is_empty()
        );
    }
}
