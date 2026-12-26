use super::*;
use crate::{Server, ServerChange};
use std::io;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use tempfile::tempdir;

#[derive(Default)]
struct Memory {
    entry: Mutex<Option<(CredentialId, Zeroizing<Vec<u8>>)>>,
    unavailable: AtomicBool,
}

impl CredentialStore for Memory {
    fn get(&self, id: CredentialId) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let saved = self.entry.lock().unwrap();
        Ok(saved
            .as_ref()
            .filter(|(key, _)| *key == id)
            .map(|(_, data)| data.clone()))
    }
    fn save(&self, id: CredentialId, data: &[u8]) -> io::Result<()> {
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(io::Error::other("private backend detail"));
        }
        let mut saved = self.entry.lock().unwrap();
        assert!(saved.is_none());
        *saved = Some((id, Zeroizing::new(data.to_vec())));
        Ok(())
    }
    fn remove(&self, id: CredentialId) -> io::Result<()> {
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut saved = self.entry.lock().unwrap();
        if saved.as_ref().is_some_and(|(key, _)| *key == id) {
            *saved = None;
        }
        Ok(())
    }
}

const TEXT: &str = "local проба🚦";

#[test]
fn saved_key_and_phrase_are_scoped_to_the_verified_server_and_path() -> Result<()> {
    let dir = tempdir()?;
    let vault = Arc::new(Memory::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone()));
    let mut writer = open()?.writer.unwrap();
    let mut entry = server();
    entry.profile.key = Some(crate::LoginKey::File(dir.path().join("identity")));
    let profile = entry.profile.clone();
    let (view, _) = writer.edit(ServerChange::Save(None, entry))?;
    let mut pending = view.save_on_login(1, &profile, TEXT)?;
    let Some(crate::Target::RememberKey { copy, .. }) = pending.key_target() else {
        panic!()
    };
    let sample = "sample identity".repeat(300);
    copy.set(Zeroizing::new(sample.clone())).unwrap();
    assert!(vault.entry.lock().unwrap().is_none());
    writer.trust(&profile, "verified")?;
    pending.trust("verified");
    writer.remember_login(&profile, "verified", Some(pending))?;
    let login = open()?.saved_login(1, &profile).unwrap();
    assert!(login.clone().read().is_none());
    assert!(login.clone().read_saved_password().is_none());
    let (key, phrase) = login.clone().read_key().unwrap();
    assert_eq!(*key, sample);
    assert_eq!(*phrase, TEXT);
    for file in std::fs::read_dir(dir.path())? {
        let bytes = std::fs::read(file?.path())?;
        assert!(!bytes.windows(15).any(|w| w == b"sample identity"));
    }
    let mut altered = login.clone();
    altered.profile.key = None;
    assert!(altered.read().is_none());
    let mut altered = login.clone();
    altered.profile.key = Some(crate::LoginKey::File(dir.path().join("other")));
    assert!(altered.read_key().is_none());
    let mut altered = login;
    altered.pin.push('x');
    assert!(altered.read_key().is_none());
    let (view, _) = writer.edit(ServerChange::ForgetPassword(
        open()?.password_reference(1).unwrap(),
    ))?;
    assert!(vault.entry.lock().unwrap().is_none());
    let missing = view.save_on_login(1, &profile, "")?;
    assert!(
        writer
            .remember_login(&profile, "verified", Some(missing))
            .is_err()
    );
    let empty = view.save_on_login(1, &profile, "")?;
    empty
        .copy
        .as_ref()
        .unwrap()
        .set(Zeroizing::new(sample))
        .unwrap();
    let saved = writer.remember_login(&profile, "verified", Some(empty))?;
    assert!(
        saved
            .saved_login(1, &profile)
            .unwrap()
            .read_key()
            .unwrap()
            .1
            .is_empty()
    );
    Ok(())
}

fn server() -> Server {
    Server {
        name: "Lab".into(),
        folder: String::new(),
        tags: Vec::new(),
        color: None,
        favorite: false,
        options: Default::default(),
        profile: Profile {
            host: "db.example".into(),
            port: 2222,
            user: "ops".into(),
            key: None,
        },
    }
}

#[test]
fn manual_logins_keep_their_account_and_host_key_scope() -> Result<()> {
    let dir = tempdir()?;
    let vault = Arc::new(Memory::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone()));
    let mut writer = open()?.writer.unwrap();
    let mut profile = server().profile;
    let initial = open()?;
    assert!(initial.account_login(&profile).is_none());
    let mut pending = initial.remember_account(&profile, TEXT)?;
    assert!(pending.server_reference().is_none());
    pending.trust("correct");
    writer.trust(&profile, "correct")?;
    let saved = writer.remember_login(&profile, "correct", Some(pending))?;
    assert!(saved.password_reference(1).is_none());
    assert_eq!(
        open()?.account_login(&profile).unwrap().read().as_deref(),
        Some(TEXT)
    );
    let login = saved.account_login(&profile).unwrap();
    assert!(login.server_reference().is_none());
    assert!(login.clone().read_saved_password().is_none());
    let mut changed = login.clone();
    changed.pin.push('x');
    assert!(changed.read().is_none());
    profile.user.make_ascii_uppercase();
    assert!(saved.account_login(&profile).unwrap().read().is_none());
    profile.user.make_ascii_lowercase();
    profile.host.make_ascii_uppercase();
    assert_eq!(
        saved.account_login(&profile).unwrap().read().as_deref(),
        Some(TEXT)
    );
    profile.port += 1;
    assert!(saved.account_login(&profile).is_none());
    profile.port -= 1;
    profile.key = Some(crate::LoginKey::File("id".into()));
    assert!(saved.account_login(&profile).is_none());
    profile.key = None;
    let change = crate::HostKeyChange {
        expected: "correct".into(),
        actual: format!("SHA256:{}", "A".repeat(43)),
    };
    let updated = writer.replace_host_key(&profile, &change, &change.actual)?;
    assert!(updated.account_login(&profile).unwrap().read().is_none());
    assert!(vault.entry.lock().unwrap().is_some());
    login.forget_account()?;
    assert!(vault.entry.lock().unwrap().is_none());
    Ok(())
}

#[test]
fn only_a_confirmed_login_can_persist_a_secret() -> Result<()> {
    let dir = tempdir()?;
    let vault = Arc::new(Memory::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone()));
    let mut writer = open()?.writer.unwrap();
    let mut data = server();
    let profile = data.profile.clone();
    let (view, _) = writer.edit(ServerChange::Save(None, data.clone()))?;
    let pending = view.save_on_login(1, &profile, TEXT)?;
    assert!(
        writer
            .remember_login(&profile, "correct", Some(pending))
            .is_err()
    );
    assert!(vault.entry.lock().unwrap().is_none());
    let mut pending = view.save_on_login(1, &profile, TEXT)?;
    let reference = pending.server_reference().unwrap();
    assert!(view.password_reference(1).is_none());
    pending.trust("correct");
    writer.trust(&profile, "correct")?;
    let saved = writer.remember_login(&profile, "correct", Some(pending))?;
    let request = saved.password_reference(1).unwrap();
    let login = saved.saved_login(1, &profile).unwrap();
    assert!(request == reference);
    assert!(login.server_reference() == Some(reference));
    assert_eq!(login.clone().read_saved_password().unwrap().as_str(), TEXT);
    let mut stale = login;
    stale.pin.push('x');
    assert!(stale.read_saved_password().is_none());
    assert!(saved.save_on_login(1, &profile, TEXT).is_err());
    assert_eq!(
        open()?.saved_login(1, &profile).unwrap().read().as_deref(),
        Some(TEXT)
    );
    assert!(!serde_json::to_string(&saved)?.contains(TEXT));
    for file in std::fs::read_dir(dir.path())? {
        let bytes = std::fs::read(file?.path())?;
        assert!(!bytes.windows(TEXT.len()).any(|w| w == TEXT.as_bytes()));
    }
    for field in 0..5 {
        let mut altered = saved.saved_login(1, &profile).unwrap();
        match field {
            0 => altered.profile.host.push('x'),
            1 => altered.profile.port += 1,
            2 => altered.profile.user.push('x'),
            3 => altered.pin.push('x'),
            _ => altered.id = CredentialId::new(3),
        }
        assert!(altered.read().is_none());
    }
    let mut routed = data.clone();
    routed.options.via.push(crate::Hop {
        host: "jump.example".into(),
        user: "ops".into(),
        port: 22,
    });
    assert!(writer.edit(ServerChange::Save(Some(1), routed)).is_err());
    data.name = "Renamed".into();
    let (renamed, _) = writer.edit(ServerChange::Save(Some(1), data.clone()))?;
    assert!(renamed.password_reference(1).is_some());
    let (copy, _) = writer.edit(ServerChange::Save(None, data.clone()))?;
    assert!(copy.password_reference(2).is_none());
    data.profile.user = "other".into();
    assert!(
        writer
            .edit(ServerChange::Save(Some(1), data.clone()))
            .is_err()
    );
    assert!(writer.edit(ServerChange::Remove(1)).is_err());
    vault.unavailable.store(true, Ordering::Relaxed);
    assert!(writer.edit(ServerChange::ForgetPassword(request)).is_err());
    assert!(open()?.password_reference(1).is_some());
    vault.unavailable.store(false, Ordering::Relaxed);
    let (forgot, _) = writer.edit(ServerChange::ForgetPassword(request))?;
    assert!(saved.saved_login(1, &profile).unwrap().read().is_none());
    assert!(forgot.password_reference(1).is_none());
    let pending = forgot.save_on_login(1, &profile, TEXT)?;
    let replacement = writer.remember_login(&profile, "correct", Some(pending))?;
    assert!(writer.edit(ServerChange::ForgetPassword(request)).is_err());
    assert_eq!(
        open()?.saved_login(1, &profile).unwrap().read().as_deref(),
        Some(TEXT)
    );
    vault.entry.lock().unwrap().take();
    writer.edit(ServerChange::ForgetPassword(
        replacement.password_reference(1).unwrap(),
    ))?;
    writer.edit(ServerChange::Save(Some(1), data))?;
    writer.edit(ServerChange::Remove(1))?;
    Ok(())
}

#[test]
fn failed_write_stale_account_and_failed_commit_leave_no_password() -> Result<()> {
    let dir = tempdir()?;
    let vault = Arc::new(Memory::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone()));
    let mut writer = open()?.writer.unwrap();
    let mut data = server();
    let profile = data.profile.clone();
    writer.trust(&profile, "key")?;
    let (view, _) = writer.edit(ServerChange::Save(None, data.clone()))?;
    let pending = || view.save_on_login(1, &profile, TEXT);
    vault.unavailable.store(true, Ordering::Relaxed);
    let Err(error) = writer.remember_login(&profile, "key", Some(pending()?)) else {
        panic!()
    };
    assert_eq!(error.to_string(), tr::password_save_failed());
    assert!(open()?.password_reference(1).is_none());
    vault.unavailable.store(false, Ordering::Relaxed);
    data.profile.host.push('x');
    writer.edit(ServerChange::Save(Some(1), data))?;
    assert!(
        writer
            .remember_login(&profile, "key", Some(pending()?))
            .is_err()
    );
    writer.edit(ServerChange::Save(Some(1), server()))?;
    writer.db.execute_batch(
        "CREATE TABLE invalid (id INTEGER REFERENCES saved_servers(id) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER reject_commit AFTER INSERT ON credential_refs
         BEGIN INSERT INTO invalid VALUES (999); END;"
    )?;
    assert!(
        writer
            .remember_login(&profile, "key", Some(pending()?))
            .is_err()
    );
    assert!(open()?.password_reference(1).is_none());
    assert!(vault.entry.lock().unwrap().is_none());
    Ok(())
}
