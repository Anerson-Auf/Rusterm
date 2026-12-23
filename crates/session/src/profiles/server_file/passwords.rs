use super::*;
use crate::Profiles;
use serde::Deserializer;
use std::collections::HashMap;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

pub struct PasswordImport {
    pub(in crate::profiles) existing: Option<i64>,
    pub(in crate::profiles) server: Server,
    pub(in crate::profiles) password: Zeroizing<String>,
}

#[derive(Deserialize)]
struct Export {
    bookmarks: Vec<Login>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Login {
    username: Option<String>,
    user: Option<String>,
    password_encrypted: bool,
    #[serde(deserialize_with = "secret")]
    password: Option<Zeroizing<String>>,
}

fn secret<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Zeroizing<String>>, D::Error> {
    Option::<String>::deserialize(d).map(|s| s.map(Zeroizing::new))
}

impl Login {
    fn take(&mut self, server: &Server) -> Option<Zeroizing<String>> {
        let user = self
            .username
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(self.user.as_deref())?;
        if user.trim() != server.profile.user || self.password_encrypted {
            return None;
        }
        self.password
            .take()
            .filter(|s| !s.is_empty() && s.len() <= 2560 && !s.contains('\0'))
    }
}

pub fn preview_file(path: &Path, profiles: &Profiles, default_user: &str) -> Result<Preview> {
    let bytes = read_file(path)?;
    let text = utf8(&bytes)?.trim_start();
    let ordinary = || preview_text(path, text, &profiles.saved, default_user);
    if !profiles.can_store_passwords()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        || !text.starts_with('{')
    {
        return ordinary();
    }
    let mut source = Vec::new();
    let Some((servers, unsupported)) =
        electerm::exported(text, default_user.trim(), |i| source.push(i))?
    else {
        return ordinary();
    };
    ensure!(
        !servers.is_empty() || unsupported > 0,
        tr::server_file_invalid()
    );
    let Ok(mut export) = serde_json::from_str::<Export>(text) else {
        return ordinary();
    };
    let mut existing = HashMap::new();
    for saved in profiles.saved.iter() {
        existing
            .entry(identity(&saved.server))
            .and_modify(|s| *s = None)
            .or_insert(Some(saved));
    }
    let mut counts = HashMap::new();
    for server in &servers {
        *counts.entry(identity(server)).or_insert(0usize) += 1;
    }
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let mut passwords = HashMap::new();
    let total = servers.len();
    for (server, index) in servers.into_iter().zip(source) {
        let key = identity(&server);
        if !seen.insert(key.clone()) {
            continue;
        }
        let id = match existing.get(&key) {
            None => None,
            Some(Some(saved))
                if saved.server.profile == server.profile
                    && profiles.password_reference(saved.id).is_none() =>
            {
                Some(saved.id)
            }
            _ => continue,
        };
        if counts[&key] == 1
            && let Some(password) = export
                .bookmarks
                .get_mut(index)
                .and_then(|s| s.take(&server))
        {
            passwords.insert(
                entries.len(),
                PasswordImport {
                    existing: id,
                    server: server.clone(),
                    password,
                },
            );
        } else if id.is_some() {
            continue;
        }
        entries.push(server);
    }
    Ok(Preview {
        local_electerm: false,
        identities: Default::default(),
        skipped: total - entries.len(),
        entries,
        unsupported,
        passwords,
    })
}

impl Preview {
    pub fn has_password(&self, index: usize) -> bool {
        self.passwords.contains_key(&index)
    }
    pub fn password_only(&self, index: usize) -> bool {
        self.passwords
            .get(&index)
            .is_some_and(|p| p.existing.is_some())
    }
    pub fn selected_counts(&self, selected: &[bool]) -> (usize, usize) {
        let mut new = 0;
        let mut credentials = 0;
        for (i, &checked) in selected.iter().enumerate() {
            if checked {
                new += usize::from(!self.password_only(i));
                credentials += usize::from(self.has_password(i));
            }
        }
        (new, credentials)
    }

    pub fn select_with_passwords(mut self, selected: &[bool]) -> ServerChange {
        let mut imports = Vec::new();
        let mut plain = Vec::new();
        for (i, (server, &checked)) in self.entries.into_iter().zip(selected).enumerate() {
            if !checked {
                continue;
            }
            if let Some(login) = self.passwords.remove(&i) {
                imports.push(login);
            } else {
                plain.push(server);
            }
        }
        ServerChange::ImportPasswords(plain, imports)
    }
}
