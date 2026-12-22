use rusterm_session::{Profile, Profiles, Server};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    Saved,
    Favorites,
    Recent,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Item {
    Folder(String, usize),
    Saved(usize, i64),
    Recent(usize, Profile),
}

pub(super) struct Index {
    pub filter: Filter,
    pub folder: String,
    pub rows: Vec<Item>,
    search: Vec<String>,
    recent_ids: Vec<(usize, Profile)>,
    next_id: usize,
}

fn address(p: &Profile) -> String {
    format!("{}\0{}", p.label(), p.port).to_lowercase()
}

pub(super) fn searchable(s: &Server) -> String {
    format!(
        "{}\0{}\0{}\0{}",
        s.name,
        address(&s.profile),
        s.folder,
        s.tags.join("\0")
    )
    .to_lowercase()
}

// A match cannot start in one field and finish in the next. In particular,
// a port must never supply missing digits in a host name.
pub(super) fn rank(fields: &str, query: &str) -> Option<(usize, usize)> {
    let mut total = (0, 0);
    for term in query.split_whitespace() {
        let (kind, gaps) = fields.split('\0').filter_map(|s| score(s, term)).min()?;
        total.0 += usize::from(kind);
        total.1 += gaps;
    }
    Some(total)
}

// Prefixes rank above substrings, then subsequences with fewer gaps.
fn score(value: &str, query: &str) -> Option<(u8, usize)> {
    if let Some(at) = value.find(query) {
        return Some((u8::from(at > 0), at));
    }
    let mut chars = value.chars();
    let mut gaps = 0;
    for ch in query.chars() {
        gaps += chars.position(|c| c == ch)?;
    }
    Some((2, gaps))
}

impl Index {
    pub fn new(profiles: &Profiles) -> Self {
        let mut index = Self {
            filter: if profiles.saved.is_empty() && !profiles.recent.is_empty() {
                Filter::Recent
            } else {
                Filter::Saved
            },
            folder: String::new(),
            rows: vec![],
            search: vec![],
            recent_ids: vec![],
            next_id: 0,
        };
        index.rebuild(profiles);
        index.filter(profiles, "");
        index
    }

    pub fn rebuild(&mut self, profiles: &Profiles) {
        self.search = profiles
            .saved
            .iter()
            .map(|item| searchable(&item.server))
            .collect();
    }

    pub fn quick_matches(&self, profiles: &Profiles, query: &str) -> Vec<usize> {
        let mut hits = Vec::new();
        for (i, (fields, saved)) in self.search.iter().zip(profiles.saved.iter()).enumerate() {
            if query.is_empty() && !saved.server.favorite {
                continue;
            }
            if let Some(score) = rank(fields, query) {
                hits.push((score, !saved.server.favorite, i));
            }
        }
        let limit = if query.is_empty() { 5 } else { 32 };
        if hits.len() > limit {
            hits.select_nth_unstable(limit);
            hits.truncate(limit);
        }
        hits.sort_unstable();
        hits.into_iter().map(|(_, _, i)| i).collect()
    }

    pub(super) fn matching(&self, query: &str) -> Vec<usize> {
        if query.is_empty() {
            return (0..self.search.len()).collect();
        }
        let mut results: Vec<_> = self
            .search
            .iter()
            .enumerate()
            .filter_map(|(i, fields)| rank(fields, query).map(|key| (key, i)))
            .collect();
        results.sort_unstable();
        results.into_iter().map(|(_, i)| i).collect()
    }

    pub fn filter(&mut self, profiles: &Profiles, query: &str) {
        let query = query.trim().to_lowercase();
        let mut matches = Vec::new();
        let mut folders = BTreeMap::<String, usize>::new();
        if self.filter == Filter::Recent {
            self.recent_ids.retain(|(_, p)| profiles.recent.contains(p));
            for p in &profiles.recent {
                if let Some(rank) = rank(&address(p), &query) {
                    let id = self
                        .recent_ids
                        .iter()
                        .find(|(_, old)| old == p)
                        .map(|(id, _)| *id)
                        .unwrap_or_else(|| {
                            self.next_id += 1;
                            self.recent_ids.push((self.next_id, p.clone()));
                            self.next_id
                        });
                    matches.push((rank, Item::Recent(id, p.clone())));
                }
            }
        } else {
            let prefix = if self.folder.is_empty() {
                String::new()
            } else {
                format!("{}/", self.folder)
            };
            for (index, item) in profiles.saved.iter().enumerate() {
                let s = &item.server;
                if self.filter == Filter::Favorites && !s.favorite {
                    continue;
                }
                if query.is_empty() && self.filter == Filter::Saved && s.folder != self.folder {
                    if let Some(child) = s
                        .folder
                        .strip_prefix(&prefix)
                        .and_then(|path| path.split('/').next())
                        .filter(|s| !s.is_empty())
                    {
                        *folders.entry(format!("{prefix}{child}")).or_default() += 1;
                    }
                    continue;
                }
                if let Some(rank) = rank(&self.search[index], &query) {
                    matches.push((rank, Item::Saved(index, item.id)));
                }
            }
        }
        if !query.is_empty() {
            matches.sort_by_key(|(score, _)| *score);
        }
        self.rows.clear();
        self.rows.extend(
            folders
                .into_iter()
                .map(|(name, count)| Item::Folder(name, count)),
        );
        self.rows.extend(matches.into_iter().map(|(_, item)| item));
    }
}
