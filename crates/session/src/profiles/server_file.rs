use super::{Profile, SavedServer, Server, ServerChange};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Write},
    path::Path,
};

mod config;
mod electerm;
mod passwords;
pub use passwords::{PasswordImport, preview_file};
#[cfg(test)]
mod tests;

const LIMIT: usize = 5000;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    format: u32,
    servers: Vec<Entry>,
}

// Keep the portable fields explicit. Adding a login method to Profile must
// never add a credential, key path or host pin to an export.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    name: String,
    folder: String,
    tags: Vec<String>,
    favorite: bool,
    color: Option<u32>,
    host: String,
    port: u16,
    user: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    via: Vec<crate::Hop>,
}

impl From<&Server> for Entry {
    fn from(server: &Server) -> Self {
        Self {
            name: server.name.clone(),
            folder: server.folder.clone(),
            tags: server.tags.clone(),
            favorite: server.favorite,
            color: server.color,
            host: server.profile.host.clone(),
            port: server.profile.port,
            user: server.profile.user.clone(),
            via: server.options.via.clone(),
        }
    }
}

impl From<Entry> for Server {
    fn from(entry: Entry) -> Self {
        Self {
            options: crate::ServerOptions {
                via: entry.via,
                ..Default::default()
            },
            name: entry.name,
            folder: entry.folder,
            tags: entry.tags,
            favorite: entry.favorite,
            color: entry.color,
            profile: Profile {
                host: entry.host,
                port: entry.port,
                user: entry.user,
                key: None,
            },
        }
    }
}

pub fn export(path: &Path, saved: &[SavedServer]) -> Result<()> {
    ensure!(saved.len() <= LIMIT, tr::server_file_large());
    let mut path = path.to_path_buf();
    if path.extension().is_none() {
        path.set_extension("json");
    }
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        tr::server_extension()
    );
    let archive = Archive {
        format: 1,
        servers: saved.iter().map(|s| Entry::from(&s.server)).collect(),
    };
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    serde_json::to_writer_pretty(&mut file, &archive)?;
    file.write_all(b"\n")?;
    ensure!(
        file.as_file().metadata()?.len() <= MAX_BYTES as u64,
        tr::server_file_large()
    );
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

pub struct Preview {
    passwords: std::collections::HashMap<usize, PasswordImport>,
    pub local_electerm: bool,
    identities: std::collections::BTreeMap<String, config::Hints>,
    pub entries: Vec<Server>,
    pub skipped: usize,
    pub unsupported: usize,
}

pub(super) fn identity(s: &Server) -> (String, String, String, u16, String, Vec<crate::Hop>) {
    (
        s.folder.clone(),
        s.name.clone(),
        s.profile.host.to_ascii_lowercase(),
        s.profile.port,
        s.profile.user.clone(),
        s.options.via.clone(),
    )
}

pub(in crate::profiles) fn new_only(saved: &[SavedServer], incoming: Vec<Server>) -> Vec<Server> {
    let mut seen: HashSet<_> = saved.iter().map(|item| identity(&item.server)).collect();
    incoming
        .into_iter()
        .filter(|server| seen.insert(identity(server)))
        .collect()
}

fn read_file(path: &Path) -> Result<zeroize::Zeroizing<Vec<u8>>> {
    let file = File::open(path)?;
    ensure!(file.metadata()?.is_file(), tr::server_file_invalid());
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, tr::server_file_large());
    Ok(bytes)
}

fn utf8(bytes: &[u8]) -> Result<&str> {
    Ok(std::str::from_utf8(bytes)
        .map_err(|_| anyhow::anyhow!(tr::server_file_invalid()))?
        .trim_start_matches('\u{feff}'))
}

pub fn preview_electerm(saved: &[SavedServer], default_user: &str) -> Result<Preview> {
    let root = dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!(tr::electerm_missing()))?
        .join("electerm");
    preview(&electerm::local::find(&root)?, saved, default_user)
}

pub fn preview(path: &Path, saved: &[SavedServer], default_user: &str) -> Result<Preview> {
    let bytes = read_file(path)?;
    preview_text(path, utf8(&bytes)?, saved, default_user)
}

fn preview_text(
    path: &Path,
    text: &str,
    saved: &[SavedServer],
    default_user: &str,
) -> Result<Preview> {
    let mut identities = std::collections::BTreeMap::new();
    let (mut entries, unsupported) = if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("nedb"))
    {
        electerm::local::read(path, text, default_user.trim())?
    } else if text.trim_start().starts_with(['{', '[']) {
        electerm::json(text.trim_start(), default_user.trim())?
    } else {
        (
            config::review(text, default_user.trim(), &mut identities)?,
            0,
        )
    };
    let count = entries.len();
    ensure!(count + unsupported > 0, tr::server_file_invalid());
    ensure!(count <= LIMIT, tr::server_file_large());
    for item in &mut entries {
        item.normalize()?;
    }
    let entries = new_only(saved, entries);
    Ok(Preview {
        passwords: Default::default(),
        local_electerm: path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("nedb")),
        identities,
        skipped: count - entries.len(),
        unsupported,
        entries,
    })
}

impl Preview {
    pub fn skipped_identity(&self, index: usize) -> Option<String> {
        self.identities
            .get(&self.entries.get(index)?.name)
            .map(config::Hints::detail)
    }

    pub fn select(self, selected: &[bool]) -> ServerChange {
        let passwords = self.passwords;
        let rows = self
            .entries
            .into_iter()
            .zip(selected)
            .enumerate()
            .filter_map(|(i, (server, enabled))| {
                (*enabled && !passwords.get(&i).is_some_and(|p| p.existing.is_some()))
                    .then_some(server)
            })
            .collect();
        ServerChange::Import(rows)
    }
}
