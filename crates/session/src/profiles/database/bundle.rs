use super::{ProfileWriter, Profiles, layout, servers, settings, snapshot, snippets};
use crate::{
    Server,
    server_file::{self, Entry},
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write},
    path::Path,
};

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    rusterm_library: u8,
    entries: Vec<Item>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Item {
    Settings(settings::File),
    Startup(layout::Layout),
    Server(Entry),
    Snippet(snippets::Draft),
}

impl Item {
    fn key(&self) -> Result<String> {
        Ok(match self {
            Self::Settings(_) => "settings".into(),
            Self::Startup(_) => "layout".into(),
            Self::Server(s) => {
                serde_json::to_string(&server_file::identity(&Server::from(s.clone())))?
            }
            Self::Snippet(d) => serde_json::to_string(&(&d.group, &d.name))?,
        })
    }

    fn label(&self) -> String {
        match self {
            Self::Settings(_) => tr::portable_settings().into(),
            Self::Startup(_) => tr::bundle_layout().into(),
            Self::Server(entry) => {
                let s = Server::from(entry.clone());
                format!("{} / {}  {}", s.folder, s.name, s.profile.label())
            }
            Self::Snippet(d) => format!("{} / {} / {}", tr::snippets(), d.group, d.name),
        }
    }
}

impl Default for Bundle {
    fn default() -> Self {
        Self {
            rusterm_library: 1,
            entries: vec![],
        }
    }
}

impl Bundle {
    pub fn read(path: &Path) -> Result<Self> {
        let f = std::fs::File::open(path)?;
        ensure!(f.metadata()?.is_file(), tr::bundle_invalid());
        let mut bytes = Vec::new();
        f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, tr::bundle_invalid());
        let mut doc: Self =
            serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!(tr::bundle_invalid()))?;
        ensure!(
            doc.rusterm_library == 1 && doc.entries.len() <= 10002,
            tr::bundle_invalid()
        );
        let (mut prefs, mut layout, mut servers, mut commands, mut size) = (false, false, 0, 0, 0);
        for item in &mut doc.entries {
            match item {
                Item::Settings(value) => {
                    ensure!(!prefs, tr::bundle_invalid());
                    settings::Settings::decode(&serde_json::to_vec(value)?)?;
                    prefs = true;
                }
                Item::Startup(l) => {
                    ensure!(
                        !layout && serde_json::to_vec(l)?.len() <= 262144,
                        tr::bad_layout()
                    );
                    l.check()?;
                    for tab in &l.tabs {
                        ensure!(
                            !matches!(
                                tab,
                                layout::Tab::Ssh {
                                    server: Some(_),
                                    ..
                                }
                            ),
                            tr::bad_layout()
                        );
                    }
                    layout = true;
                }
                Item::Server(raw) => {
                    servers += 1;
                    let mut server = Server::from(raw.clone());
                    server.normalize()?;
                    ensure!(
                        servers <= 5000
                            && server.name.len()
                                + server.folder.len()
                                + server.tags.iter().map(String::len).sum::<usize>()
                                <= 16384,
                        tr::bundle_invalid()
                    );
                    *raw = Entry::from(&server);
                }
                Item::Snippet(raw) => {
                    commands += 1;
                    *raw = std::mem::take(raw).normalized()?;
                    size += raw.group.len() + raw.name.len() + raw.body.len();
                    ensure!(
                        commands <= 5000 && size <= 8 * 1024 * 1024,
                        tr::snippet_limit()
                    );
                }
            }
        }
        Ok(doc)
    }

    fn local(db: &Connection, active: &settings::Settings) -> Result<Self> {
        let mut doc = Self::default();
        ensure!(
            settings::read(db)?.as_ref().is_none_or(|s| s == active),
            tr::settings_changed()
        );
        doc.entries
            .push(Item::Settings(serde_json::from_slice(&active.encode()?)?));
        if let Some(mut startup) = layout::read(db)? {
            for tab in &mut startup.tabs {
                if let layout::Tab::Ssh { server, .. } = tab {
                    *server = None;
                }
            }
            doc.entries.push(Item::Startup(startup));
        }
        let saved = servers::read(db)?;
        ensure!(saved.len() <= 5000, tr::server_file_large());
        doc.entries
            .extend(saved.iter().map(|s| Item::Server(Entry::from(&s.server))));
        doc.entries.extend(
            snippets::read(db)?
                .iter()
                .map(|s| Item::Snippet(s.draft.clone())),
        );
        Ok(doc)
    }

    pub fn review(self, offered: Self) -> Result<Plan> {
        let mut current = HashMap::<String, Option<usize>>::new();
        let mut seen = HashSet::new();
        for (i, item) in self.entries.iter().enumerate() {
            seen.insert(serde_json::to_vec(item)?);
            current
                .entry(item.key()?)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        let mut changes = vec![];
        let mut used = HashSet::new();
        let mut counts = HashMap::new();
        for item in &offered.entries {
            *counts.entry(item.key()?).or_insert(0usize) += 1;
        }
        for item in offered.entries {
            if !seen.insert(serde_json::to_vec(&item)?) {
                continue;
            }
            let key = item.key()?;
            // Ambiguous names must not overwrite an arbitrary local record.
            let previous = current
                .get(&key)
                .copied()
                .flatten()
                .filter(|&i| counts[&key] == 1 && used.insert(i));
            changes.push(Change { previous, item });
        }
        Ok(Plan {
            base: self,
            changes,
        })
    }
}

pub struct Plan {
    base: Bundle,
    changes: Vec<Change>,
}

struct Change {
    previous: Option<usize>,
    item: Item,
}

impl Plan {
    pub fn len(&self) -> usize {
        self.changes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
    pub fn label(&self, i: usize) -> String {
        self.changes[i].item.label()
    }
    pub fn replaces(&self, i: usize) -> bool {
        self.changes[i].previous.is_some()
    }
    pub fn snippet(&self, i: usize) -> bool {
        matches!(self.changes[i].item, Item::Snippet(_))
    }
    pub fn detail(&self, i: usize) -> (Option<String>, String) {
        let c = &self.changes[i];
        let show = |item: &Item| serde_json::to_string_pretty(item).unwrap_or_default();
        (
            c.previous.map(|j| show(&self.base.entries[j])),
            show(&c.item),
        )
    }

    fn selected<'a>(&'a self, choices: &'a [bool]) -> Result<impl Iterator<Item = &'a Change>> {
        ensure!(
            choices.len() == self.len() && choices.contains(&true),
            tr::bundle_invalid()
        );
        Ok(self
            .changes
            .iter()
            .zip(choices)
            .filter_map(|(c, yes)| yes.then_some(c)))
    }

    pub fn encode(&self, choices: &[bool]) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Output<'a> {
            rusterm_library: u8,
            entries: Vec<&'a Item>,
        }
        let mut entries: Vec<_> = self.base.entries.iter().collect();
        for change in self.selected(choices)? {
            if let Some(i) = change.previous {
                entries[i] = &change.item;
            } else {
                entries.push(&change.item);
            }
        }
        let bytes = serde_json::to_vec(&Output {
            rusterm_library: 1,
            entries,
        })?;
        Bundle::decode(&bytes)?;
        Ok(bytes)
    }

    pub fn save(&self, choices: &[bool], path: &Path) -> Result<()> {
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
            tr::server_extension()
        );
        let bytes = self.encode(choices)?;
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

pub struct Applied {
    pub settings: Option<settings::Settings>,
    pub profiles: Profiles,
    pub snippets: snippets::Snapshot,
    pub startup: bool,
}

impl ProfileWriter {
    pub fn bundle(&mut self, active: &settings::Settings) -> Result<Bundle> {
        let tx = self.db.transaction()?;
        let data = Bundle::local(&tx, active)?;
        tx.commit()?;
        Ok(data)
    }

    pub fn apply_bundle(
        &mut self,
        active: &settings::Settings,
        plan: &Plan,
        choices: &[bool],
    ) -> Result<Applied> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let local = Bundle::local(&tx, active)?;
        ensure!(
            serde_json::to_vec(&local)? == serde_json::to_vec(&plan.base)?,
            tr::settings_changed()
        );
        let saved = servers::read(&tx)?;
        let commands = snippets::read(&tx)?;
        let mut next = None;
        let mut server_ids = HashMap::new();
        let mut command_ids = HashMap::new();
        let mut servers = saved.iter();
        let mut drafts = commands.iter();
        for (i, item) in local.entries.iter().enumerate() {
            match item {
                Item::Server(_) => {
                    server_ids.insert(
                        i,
                        servers
                            .next()
                            .ok_or_else(|| anyhow::anyhow!(tr::settings_changed()))?,
                    );
                }
                Item::Snippet(_) => {
                    command_ids.insert(
                        i,
                        drafts
                            .next()
                            .ok_or_else(|| anyhow::anyhow!(tr::settings_changed()))?
                            .version,
                    );
                }
                _ => {}
            }
        }
        for change in plan.selected(choices)? {
            match &change.item {
                Item::Settings(data) => {
                    let value = settings::Settings::decode(&serde_json::to_vec(data)?)?;
                    settings::write(&tx, &value)?;
                    next = Some(value);
                }
                Item::Startup(layout) => layout::write(&tx, Some(layout))?,
                Item::Server(entry) => {
                    let mut s = Server::from(entry.clone());
                    let original = change.previous.map(|i| server_ids[&i]);
                    if let Some(old) = original {
                        // Only portable metadata changes on an existing login.
                        s.profile = old.server.profile.clone();
                        s.options = old.server.options.clone();
                    }
                    servers::save(&tx, original.map(|r| r.id), s)?;
                }
                Item::Snippet(draft) => snippets::write(
                    &tx,
                    snippets::Change::Write(
                        change.previous.map(|i| command_ids[&i]),
                        draft.clone(),
                    ),
                )?,
            }
        }
        let mut profiles = snapshot(&tx, &self.vault)?;
        profiles.saved = servers::read(&tx)?;
        ensure!(profiles.saved.len() <= 5000, tr::server_file_large());
        let snippets = snippets::read(&tx)?;
        let startup = layout::read(&tx)?.is_some();
        tx.commit()?;
        self.saved = profiles.saved.clone();
        Ok(Applied {
            settings: next,
            profiles,
            snippets,
            startup,
        })
    }
}

#[cfg(test)]
mod tests;
