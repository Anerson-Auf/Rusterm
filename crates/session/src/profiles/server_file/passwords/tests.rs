use super::*;
use crate::credentials::{CredentialData, CredentialId, CredentialStore};
use std::{
    fs, io,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Vault(Mutex<HashMap<CredentialId, CredentialData>>);
impl CredentialStore for Vault {
    fn get(&self, id: CredentialId) -> io::Result<Option<CredentialData>> {
        Ok(self.0.lock().unwrap().get(&id).cloned())
    }
    fn save(&self, id: CredentialId, data: &[u8]) -> io::Result<()> {
        if data.ends_with(b"fail-write") {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.0
            .lock()
            .unwrap()
            .insert(id, Zeroizing::new(data.to_vec()));
        Ok(())
    }
    fn remove(&self, id: CredentialId) -> io::Result<()> {
        self.0.lock().unwrap().remove(&id);
        Ok(())
    }
}

#[test]
fn existing_profiles_can_receive_missing_passwords_without_replacing_saved_logins() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("electerm-all-data.json");
    let db = dir.path().join("db");
    let vault = Arc::new(Vault::default());
    let open = || Profiles::open_with_store(&db, Some(vault.clone()));
    let mut writer = open()?.writer.take().unwrap();
    fs::write(
        &file,
        r#"{"bookmarks":[
        {"id":"a","host":"db","username":"user","password":" pw-unique-α "},
        {"id":"b","host":"b","username":"user","password":"second"},
        {"id":"c","type":"rdp","host":"rdp","password":"unsupported"},
        {"id":"d","host":"file","username":"user","passwordEncrypted":true,"password":"encrypted"},
        {"id":"e","host":"alias","password":"no-login"}]}"#,
    )?;
    let data = preview_file(&file, &open()?, "default")?;
    assert_eq!(data.selected_counts(&[true; 4]), (4, 2));
    let main = data.entries[0].profile.clone();
    let (saved, _) = writer.edit(data.select(&[true, false, false, false]))?;
    assert!(vault.0.lock().unwrap().is_empty());
    let review = || preview_file(&file, &saved, "default");
    let selected = review()?;
    assert!(selected.password_only(0));
    assert_eq!(selected.selected_counts(&[true; 4]), (3, 2));
    let stale = review()?.select_with_passwords(&[true]);
    let (imported, _) = writer.edit(selected.select_with_passwords(&[true, true, false, false]))?;
    assert_eq!(imported.saved.len(), 2);
    assert!(writer.edit(stale).is_err());
    assert_eq!(vault.0.lock().unwrap().len(), 2);
    assert!(open()?.saved_login(1, &main).unwrap().read().is_none());
    assert!(open()?.fingerprint(&main).is_none());
    writer.trust(&main, "verified")?;
    assert_eq!(
        open()?.saved_login(1, &main).unwrap().read().as_deref(),
        Some(" pw-unique-α ")
    );
    let next = preview_file(&file, &open()?, "default")?;
    assert_eq!(next.selected_counts(&[true; 2]), (2, 0));
    for file in fs::read_dir(&db)? {
        assert!(
            !fs::read(file?.path())?
                .windows(9)
                .any(|s| s == b"pw-unique")
        );
    }
    Ok(())
}

#[test]
fn failed_batch_leaves_no_profiles_or_passwords_and_ambiguous_entries_are_skipped() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("export.json");
    let vault = Arc::new(Vault::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone()));
    let mut writer = open()?.writer.take().unwrap();
    fs::write(
        &file,
        r#"{"bookmarks":[
        {"host":"a","username":"ops","password":"first"},
        {"host":"b","username":"ops","password":"fail-write"},
        {"host":"c","username":"ops","password":"never"},
        {"host":"c","username":"ops","password":"ambiguous"}]}"#,
    )?;
    let data = preview_file(&file, &open()?, "")?;
    assert_eq!(data.selected_counts(&[true; 3]), (3, 2));
    writer.trust(&data.entries[0].profile, "trusted")?;
    assert!(writer.edit(data.select_with_passwords(&[true; 3])).is_err());
    assert!(vault.0.lock().unwrap().is_empty());
    assert!(open()?.saved.is_empty());
    let review = preview_file(&file, &open()?, "")?;
    let profile = review.entries[0].profile.clone();
    let (saved, _) = writer.edit(review.select_with_passwords(&[true, false, false]))?;
    assert_eq!(
        saved.saved_login(1, &profile).unwrap().read().as_deref(),
        Some("first")
    );
    Ok(())
}
