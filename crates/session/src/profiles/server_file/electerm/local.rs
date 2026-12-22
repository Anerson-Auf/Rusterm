use super::{Bookmarks, Export, Id, LIMIT, Server, decode, servers};
use crate::server_file::{read_file, utf8};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

const BOOKMARKS: &str = "electerm.bookmarks.nedb";

pub(in crate::profiles::server_file) fn find(root: &Path) -> Result<PathBuf> {
    let mut candidates = vec![root.join(BOOKMARKS)];
    let users = root.join("users");
    if users.is_dir() {
        for item in fs::read_dir(users)? {
            let item = item?;
            if item.file_type()?.is_dir() {
                candidates.push(item.path().join(BOOKMARKS));
            }
        }
    }
    let mut found = candidates
        .into_iter()
        .filter(|path| fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0));
    let path = found
        .next()
        .ok_or_else(|| anyhow::anyhow!(tr::electerm_missing()))?;
    ensure!(found.next().is_none(), tr::electerm_multiple());
    Ok(path)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Header {
    #[serde(rename = "_id")]
    id: Option<Id>,
    #[serde(rename = "$$deleted")]
    deleted: bool,
    #[serde(rename = "$$indexCreated")]
    created: Option<serde::de::IgnoredAny>,
    #[serde(rename = "$$indexRemoved")]
    removed: Option<serde::de::IgnoredAny>,
}

fn records<T: DeserializeOwned>(text: &str) -> Result<Vec<T>> {
    let mut live = HashMap::new();
    for (index, line) in text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
    {
        let header: Header = decode(line)?;
        if header.created.is_some() || header.removed.is_some() {
            continue;
        }
        let id = header
            .id
            .ok_or_else(|| anyhow::anyhow!(tr::server_file_invalid()))?;
        if header.deleted {
            live.remove(&id);
        } else {
            live.insert(id, (index, line));
            ensure!(live.len() <= LIMIT, tr::server_file_large());
        }
    }
    let mut rows: Vec<_> = live.into_values().collect();
    rows.sort_unstable_by_key(|(index, _)| *index);
    rows.into_iter().map(|(_, line)| decode(line)).collect()
}

pub(in crate::profiles::server_file) fn read(
    path: &Path,
    text: &str,
    fallback: &str,
) -> Result<(Vec<Server>, usize)> {
    let bookmarks = Bookmarks(records(text)?);
    let mut groups = vec![];
    if path
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case(BOOKMARKS))
    {
        let path = path.with_file_name("electerm.bookmarkGroups.nedb");
        if path.try_exists()? {
            ensure!(
                path.symlink_metadata()?.is_file(),
                tr::server_file_invalid()
            );
            groups = records(utf8(&read_file(&path)?)?)?;
        }
    }
    servers(Export { bookmarks, groups }, fallback)
}
