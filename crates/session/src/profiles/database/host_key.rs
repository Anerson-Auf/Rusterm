use super::{Profile, ProfileWriter, Profiles, Result, TransactionBehavior, ensure, snapshot, tr};
use crate::HostKeyChange;

impl ProfileWriter {
    pub fn replace_host_key(
        &mut self,
        profile: &Profile,
        change: &HostKeyChange,
        verified: &str,
    ) -> Result<Profiles> {
        profile.validate()?;
        ensure!(change.matches(verified), tr::host_mismatch());
        let endpoint = profile.endpoint();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut query = tx.prepare(
                "SELECT s.profile FROM credential_refs c JOIN saved_servers s ON c.server_id=s.id",
            )?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let saved: Profile = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
                ensure!(saved.endpoint() != endpoint, tr::host_password());
            }
        }
        let count = tx.execute(
            "UPDATE known_hosts SET fingerprint=?1 WHERE endpoint=?2 AND fingerprint=?3",
            (verified, &endpoint, change.expected()),
        )?;
        ensure!(count == 1, tr::host_changed());
        tx.execute(
            "DELETE FROM verified_accounts WHERE endpoint=?1",
            [&endpoint],
        )?;
        let mut next = snapshot(&tx, &self.vault)?;
        next.saved = self.saved.clone();
        tx.commit()?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Server, ServerChange};

    fn test_profile() -> Profile {
        Profile {
            host: "db.example".into(),
            port: 22,
            user: "ops".into(),
            key: None,
        }
    }

    fn change() -> HostKeyChange {
        HostKeyChange {
            expected: "old".into(),
            actual: format!("SHA256:{}", "A".repeat(43)),
        }
    }

    #[test]
    fn only_a_matching_pin_can_change_and_stale_logins_cannot_reauthorize_checks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let open = || Profiles::open_with_store(dir.path(), None);
        let mut writer = open()?.writer.unwrap();
        let mut late = open()?.writer.unwrap();
        let profile = test_profile();
        let mut other = profile.clone();
        other.user = "admin".into();
        let mut alternate = profile.clone();
        alternate.port = 2222;
        for login in [&profile, &other, &alternate] {
            writer.trust(login, "old")?;
            writer.remember_login(login, "old", None)?;
        }
        let change = change();
        let new = &change.actual;
        assert!(writer.replace_host_key(&profile, &change, "old").is_err());
        assert!(
            writer
                .replace_host_key(&profile, &change, &new[..48])
                .is_err()
        );
        assert_eq!(open()?.equipment_pin(&profile).as_deref(), Some("old"));
        let saved = writer.replace_host_key(&profile, &change, new)?;
        assert_eq!(saved.fingerprint(&profile).as_ref(), Some(new));
        assert!(saved.recent.contains(&profile));
        assert!(saved.equipment_pin(&profile).is_none());
        assert!(open()?.equipment_pin(&other).is_none());
        assert_eq!(saved.equipment_pin(&alternate).as_deref(), Some("old"));
        assert!(late.replace_host_key(&profile, &change, new).is_err());
        assert!(late.remember_login(&profile, "old", None).is_err());
        assert!(open()?.equipment_pin(&profile).is_none());
        let next = writer.remember_login(&profile, new, None)?;
        assert_eq!(next.equipment_pin(&profile).as_ref(), Some(new));
        assert!(next.equipment_pin(&other).is_none());
        Ok(())
    }

    #[test]
    fn credential_references_and_failed_writes_leave_the_pin_intact() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let open = || Profiles::open_with_store(dir.path(), None);
        let mut writer = open()?.writer.unwrap();
        let profile = test_profile();
        let change = change();
        let new = &change.actual;
        writer.trust(&profile, "old")?;
        writer.remember_login(&profile, "old", None)?;
        writer.db.execute_batch(
            "CREATE TRIGGER reject_cleanup BEFORE DELETE ON verified_accounts
             BEGIN SELECT RAISE(ABORT,'test failure'); END;",
        )?;
        assert!(writer.replace_host_key(&profile, &change, new).is_err());
        assert_eq!(open()?.equipment_pin(&profile).as_deref(), Some("old"));
        let mut saved = profile.clone();
        saved.host.make_ascii_uppercase();
        saved.user = "another".into();
        writer.edit(ServerChange::Save(
            None,
            Server {
                name: "Lab".into(),
                folder: String::new(),
                tags: vec![],
                profile: saved,
                favorite: false,
                color: None,
                options: Default::default(),
            },
        ))?;
        writer.db.execute(
            "INSERT INTO credential_refs VALUES(1,?1)",
            [uuid::Uuid::new_v4().to_string()],
        )?;
        let Err(e) = writer.replace_host_key(&profile, &change, new) else {
            panic!()
        };
        assert_eq!(e.to_string(), tr::host_password());
        assert_eq!(open()?.equipment_pin(&profile).as_deref(), Some("old"));
        Ok(())
    }
}
