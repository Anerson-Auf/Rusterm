use super::{Profile, ProfileWriter, Profiles, snapshot};
use crate::appearance::Typography;
use crate::forwarding::Rule;
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerOptions {
    /// Seconds between keepalive messages. Zero disables them.
    pub keepalive: u16,
    #[serde(with = "tmux", skip_serializing_if = "Option::is_none")]
    pub tmux: Option<crate::TmuxSession>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<crate::Hop>,
    pub typography: Option<Typography>,
    #[serde(
        with = "super::layout::portable::presets",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub tunnels: Vec<Rule>,
}

mod tmux {
    use crate::TmuxSession;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        session: &Option<TmuxSession>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match session {
            Some(tmux) => s.serialize_str(tmux.name()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<TmuxSession>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|s| {
                TmuxSession::new(&s)
                    .ok_or_else(|| serde::de::Error::custom(rusterm_i18n::tmux_invalid()))
            })
            .transpose()
    }
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            keepalive: 20,
            tmux: None,
            via: vec![],
            typography: None,
            tunnels: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub options: ServerOptions,
    pub name: String,
    pub folder: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub color: Option<u32>,
    pub profile: Profile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedServer {
    pub id: i64,
    pub server: Server,
}

pub enum ServerChange {
    Save(Option<i64>, Server),
    Tunnel {
        expected: Box<SavedServer>,
        rule: Rule,
        keep: bool,
    },
    Remove(i64),
    ForgetPassword(super::passwords::ForgetPassword),
    Import(Vec<Server>),
    ImportPasswords(Vec<Server>, Vec<crate::server_file::PasswordImport>),
}

impl Server {
    pub(in crate::profiles) fn normalize(&mut self) -> Result<()> {
        self.profile.validate()?;
        let rules = &self.options.tunnels;
        ensure!(
            rules.len() <= 8
                && rules
                    .iter()
                    .enumerate()
                    .all(|(i, r)| r.valid() && !rules[..i].contains(r)),
            tr::tunnel_invalid()
        );
        crate::Hop::validate(&self.options.via, &self.profile)?;
        if let Some(text) = &self.options.typography {
            text.validate()?;
        }
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() {
            self.name = self.profile.label();
        }
        let folders: Vec<_> = self
            .folder
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        ensure!(
            folders.iter().all(|s| !matches!(*s, "." | ".."))
                && !self
                    .name
                    .chars()
                    .chain(self.folder.chars())
                    .any(char::is_control)
                && self.color.is_none_or(|rgb| rgb <= 0xffffff),
            tr::invalid_server()
        );
        self.folder = folders.join("/");
        for tag in &mut self.tags {
            *tag = tag.trim().to_owned();
            ensure!(
                !tag.contains(',') && !tag.chars().any(char::is_control),
                tr::invalid_server()
            );
        }
        self.tags.retain(|tag| !tag.is_empty());
        self.tags.sort_unstable();
        self.tags.dedup();
        Ok(())
    }
}

fn stored_options(db: &Connection, id: i64) -> Result<(Profile, ServerOptions)> {
    use rusqlite::OptionalExtension;
    let (profile, options): (String, String) = db
        .query_row(
            "SELECT profile, settings FROM saved_servers WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| anyhow::anyhow!(tr::server_missing()))?;
    Ok((
        serde_json::from_str(&profile)?,
        serde_json::from_str(&options)?,
    ))
}

pub(super) fn read(db: &Connection) -> Result<Arc<[SavedServer]>> {
    let mut servers = BTreeMap::new();
    let mut statement = db.prepare(
        "SELECT id, name, folder, profile, favorite, color, settings FROM saved_servers",
    )?;
    let mut rows = statement.query(())?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        servers.insert(
            id,
            SavedServer {
                id,
                server: Server {
                    name: row.get(1)?,
                    folder: row.get(2)?,
                    profile: serde_json::from_str(row.get_ref(3)?.as_str()?)?,
                    favorite: row.get(4)?,
                    color: row.get(5)?,
                    options: serde_json::from_str(row.get_ref(6)?.as_str()?)?,
                    tags: Vec::new(),
                },
            },
        );
    }
    let mut statement = db.prepare("SELECT server_id, tag FROM profile_tags")?;
    let mut rows = statement.query(())?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let item = servers
            .get_mut(&id)
            .ok_or_else(|| anyhow::anyhow!(tr::database_invalid()))?;
        item.server.tags.push(row.get(1)?);
    }
    let mut saved: Vec<_> = servers.into_values().collect();
    for item in &mut saved {
        item.server.normalize()?;
    }
    saved.sort_by_cached_key(|s| s.server.name.to_lowercase());
    Ok(saved.into())
}

pub(super) fn save(db: &Connection, id: Option<i64>, mut server: Server) -> Result<i64> {
    server.normalize()?;
    // An open editor may predate a tunnel edit in another window.
    server.options.tunnels.clear();
    if let Some(id) = id {
        let (profile, previous) = stored_options(db, id)?;
        if profile == server.profile && previous.via == server.options.via {
            server.options.tunnels = previous.tunnels;
        }
    }
    db.execute(
        "INSERT INTO groups(path) VALUES (?1) ON CONFLICT DO NOTHING",
        [&server.folder],
    )?;
    let profile = serde_json::to_string(&server.profile)?;
    let settings = serde_json::to_string(&server.options)?;
    let id = if let Some(id) = id {
        let direct = server.options.via.is_empty().then_some(&server.profile);
        super::passwords::check_edit(db, id, direct)?;
        let changed = db.execute(
            "UPDATE saved_servers SET name=?1, folder=?2, profile=?3, favorite=?4, color=?5, settings=?6 WHERE id=?7",
            params![server.name, server.folder, profile, server.favorite, server.color, settings, id],
        )?;
        ensure!(changed == 1, tr::server_missing());
        db.execute("DELETE FROM profile_tags WHERE server_id=?1", [id])?;
        id
    } else {
        db.query_row(
            "INSERT INTO saved_servers(name, folder, profile, favorite, color, settings)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
            params![
                server.name,
                server.folder,
                profile,
                server.favorite,
                server.color,
                settings
            ],
            |r| r.get(0),
        )?
    };
    let mut add = db.prepare("INSERT INTO profile_tags VALUES (?1, ?2)")?;
    for tag in server.tags {
        add.execute((id, tag))?;
    }
    Ok(id)
}

impl ProfileWriter {
    pub fn edit(&mut self, change: ServerChange) -> Result<(Profiles, Option<i64>)> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut writes = vec![];
        let selected = match change {
            ServerChange::Save(id, server) => Some(save(&tx, id, server)?),
            ServerChange::Tunnel {
                expected,
                rule,
                keep,
            } => {
                let (profile, mut options) = stored_options(&tx, expected.id)?;
                ensure!(
                    profile == expected.server.profile
                        && options.via == expected.server.options.via
                        && options.tunnels == expected.server.options.tunnels,
                    tr::tunnel_changed()
                );
                ensure!(rule.valid(), tr::tunnel_invalid());
                if keep {
                    ensure!(options.tunnels.len() < 8, tr::tunnel_preset_limit());
                    ensure!(!options.tunnels.contains(&rule), tr::tunnel_changed());
                    options.tunnels.push(rule);
                } else {
                    ensure!(options.tunnels.contains(&rule), tr::tunnel_changed());
                    options.tunnels.retain(|entry| entry != &rule);
                }
                tx.execute(
                    "UPDATE saved_servers SET settings=?1 WHERE id=?2",
                    params![serde_json::to_string(&options)?, expected.id],
                )?;
                Some(expected.id)
            }
            ServerChange::ImportPasswords(plain, imports) => {
                let current = read(&tx)?;
                let mut seen = std::collections::HashMap::new();
                for saved in current.iter() {
                    seen.entry(crate::server_file::identity(&saved.server))
                        .and_modify(|s| *s = None)
                        .or_insert(Some(saved));
                }
                ensure!(!imports.is_empty(), tr::server_import_changed());
                for mut server in plain {
                    server.normalize()?;
                    ensure!(
                        server.profile.key.is_none()
                            && seen
                                .insert(crate::server_file::identity(&server), None)
                                .is_none(),
                        tr::server_import_changed()
                    );
                    save(&tx, None, server)?;
                }
                for import in imports {
                    let server = import.server;
                    let profile = server.profile.clone();
                    let identity = crate::server_file::identity(&server);
                    let id = if let Some(id) = import.existing {
                        ensure!(
                            seen.get(&identity)
                                .copied()
                                .flatten()
                                .is_some_and(|s| s.id == id && s.server.profile == profile),
                            tr::server_import_changed()
                        );
                        id
                    } else {
                        ensure!(
                            seen.insert(identity, None).is_none(),
                            tr::server_import_changed()
                        );
                        save(&tx, None, server)?
                    };
                    writes.push(super::passwords::import(
                        &tx,
                        self.vault.as_deref(),
                        id,
                        &profile,
                        import.password,
                    )?);
                }
                None
            }
            ServerChange::Import(mut servers) => {
                for server in &mut servers {
                    server.normalize()?;
                    ensure!(server.profile.key.is_none(), tr::server_file_invalid());
                }
                let count = servers.len();
                let unique = crate::server_file::new_only(&read(&tx)?, servers);
                ensure!(
                    count > 0 && count == unique.len(),
                    tr::server_import_changed()
                );
                for server in unique {
                    save(&tx, None, server)?;
                }
                None
            }
            ServerChange::ForgetPassword(request) => {
                request.remove(&tx, self.vault.as_deref())?;
                None
            }
            ServerChange::Remove(id) => {
                super::passwords::check_edit(&tx, id, None)?;
                let count = tx.execute("DELETE FROM saved_servers WHERE id=?1", [id])?;
                ensure!(count == 1, tr::server_missing());
                None
            }
        };
        tx.execute(
            "DELETE FROM groups WHERE path NOT IN (SELECT folder FROM saved_servers)",
            (),
        )?;
        let mut next = snapshot(&tx, &self.vault)?;
        next.saved = read(&tx)?;
        super::passwords::commit_batch(tx, writes)?;
        self.saved = next.saved.clone();
        Ok((next, selected))
    }
}
