use super::*;
use ring::digest::{Context as Digest, SHA256};
use std::io;
use windows_sys::Win32::Security::Credentials::*;
use zeroize::{Zeroize, Zeroizing};

fn target(profile: &Profile, pin: &str) -> Option<Vec<u16>> {
    if profile.key.is_some() || profile.validate().is_err() || pin.is_empty() {
        return None;
    }
    let mut digest = Digest::new(&SHA256);
    for value in [profile.endpoint().as_str(), profile.user.as_str(), pin] {
        digest.update(&(value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    }
    let hash: String = digest
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(format!("Rusterm/SSH/{hash}\0").encode_utf16().collect())
}

fn write(mut name: Vec<u16>, mut password: Zeroizing<String>) -> io::Result<()> {
    if password.is_empty() || password.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlob: password.as_mut_ptr(),
        CredentialBlobSize: password.len() as u32,
        ..Default::default()
    };
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn read(name: &[u16]) -> io::Result<Zeroizing<String>> {
    let mut ptr = std::ptr::null_mut();
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = unsafe {
        let entry = &*ptr;
        if entry.CredentialBlob.is_null()
            || entry.CredentialBlobSize == 0
            || entry.CredentialBlobSize > CRED_MAX_CREDENTIAL_BLOB_SIZE
        {
            Err(io::ErrorKind::InvalidData.into())
        } else {
            let bytes = std::slice::from_raw_parts_mut(
                entry.CredentialBlob,
                entry.CredentialBlobSize as usize,
            );
            let result = std::str::from_utf8(bytes)
                .map(|s| Zeroizing::new(s.to_owned()))
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidData));
            bytes.zeroize();
            result
        }
    };
    unsafe { CredFree(ptr.cast()) };
    result
}

fn forget(name: &[u16]) -> io::Result<()> {
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Tab {
    pub(in crate::workspace) fn store_password(
        &mut self,
        profiles: &Profiles,
        cx: &mut Context<Workspace>,
    ) {
        let Some(password) = self.pending_password.take() else {
            return;
        };
        let Some(name) = self
            .profile
            .as_ref()
            .and_then(|p| target(p, &profiles.fingerprint(p)?))
        else {
            self.error = Some(tr::vault_write_error().into());
            return;
        };
        let session = self.session.id;
        let task = cx
            .background_executor()
            .spawn(async move { write(name, password) });
        cx.spawn(async move |view, cx| {
            if task.await.is_err() {
                let _ = view.update(cx, |v, cx| {
                    if let Some(t) = v.tabs.iter_mut().find(|t| t.session.id == session) {
                        t.error = Some(tr::vault_write_error().into());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

impl Workspace {
    pub(super) fn vault_controls(&self, cx: &Context<Self>) -> Div {
        let remember = self.form.remember;
        let enabled = !self.form.vault_busy && self.storage_error.is_none();
        row()
            .gap_1()
            .child(
                Button::new("remember-password")
                    .ghost()
                    .xsmall()
                    .icon(if remember {
                        IconName::Check
                    } else {
                        IconName::Plus
                    })
                    .label(tr::vault_save())
                    .tooltip(tr::vault_save_hint())
                    .aria_selected(remember)
                    .when(remember, |b| b.bg(rgb(colors(cx).selection)))
                    .disabled(!enabled)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.form.remember = !remember;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("use-password")
                    .small()
                    .label(tr::vault_login())
                    .disabled(!enabled)
                    .on_click(cx.listener(|v, _, w, cx| v.vault_request(false, w, cx))),
            )
            .child(
                icon("forget-password", IconName::Close, tr::vault_forget())
                    .disabled(!enabled)
                    .on_click(cx.listener(|v, _, w, cx| v.vault_request(true, w, cx))),
            )
    }

    fn vault_request(&mut self, delete: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.vault_busy || self.storage_error.is_some() {
            return;
        }
        let result = self.form.profile(cx).ok().and_then(|profile| {
            let pin = self.profiles.fingerprint(&profile)?;
            let name = target(&profile, &pin)?;
            Some((profile, pin, name))
        });
        let Some((profile, pin, name)) = result else {
            self.form.error = Some(tr::vault_unverified().into());
            cx.notify();
            return;
        };
        let prompt = delete.then(|| {
            w.prompt(
                PromptLevel::Warning,
                tr::vault_forget(),
                Some(&format!("{}:{}", profile.label(), profile.port)),
                &[tr::cancel(), tr::vault_forget()],
                cx,
            )
        });
        self.form.vault_busy = true;
        self.form.error = None;
        cx.notify();
        cx.spawn_in(w, async move |view, cx| {
            let outcome = if let Some(prompt) = prompt {
                if matches!(prompt.await, Ok(1)) {
                    Some(
                        cx.background_executor()
                            .spawn(async move { forget(&name).map(|_| None) })
                            .await,
                    )
                } else {
                    None
                }
            } else {
                Some(
                    cx.background_executor()
                        .spawn(async move { read(&name).map(Some) })
                        .await,
                )
            };
            let _ = view.update_in(cx, |v, w, cx| {
                v.form.vault_busy = false;
                cx.notify();
                if v.active.is_some()
                    || v.equipment.visible
                    || v.editor.is_some()
                    || v.search.is_some()
                    || v.form.profile(cx).as_ref().ok() != Some(&profile)
                    || v.profiles.fingerprint(&profile).as_ref() != Some(&pin)
                {
                    return;
                }
                match outcome {
                    Some(Ok(Some(mut password))) => {
                        v.form.remember = false;
                        v.form
                            .secret
                            .update(cx, |input, cx| input.set_value("", w, cx));
                        v.start(
                            Target::Ssh {
                                profile,
                                pin: Some(pin),
                                secret: std::mem::take(&mut *password),
                            },
                            w,
                            cx,
                        );
                    }
                    Some(Ok(None)) => {
                        v.form.remember = false;
                        v.form.vault_notice = true;
                    }
                    Some(Err(_)) => v.form.error = Some(tr::vault_unavailable().into()),
                    None => {}
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{LoginKey, Profile, target};
    #[test]
    fn passwords_are_scoped_to_account_endpoint_and_host_key() {
        let mut p = Profile {
            user: "user".into(),
            host: "host".into(),
            port: 22,
            key: None,
        };
        let first = target(&p, "key").unwrap();
        assert_eq!(first.last(), Some(&0));
        assert_eq!(target(&p, ""), None);
        assert_ne!(target(&p, "new key").unwrap(), first);
        p.user = "USER".into();
        assert_ne!(target(&p, "key").unwrap(), first);
        p.user = "user".into();
        p.host = "HOST".into();
        assert_eq!(target(&p, "key").unwrap(), first);
        p.port = 2200;
        assert_ne!(target(&p, "key").unwrap(), first);
        p.key = Some(LoginKey::File("id".into()));
        assert!(target(&p, "key").is_none());
    }
}
