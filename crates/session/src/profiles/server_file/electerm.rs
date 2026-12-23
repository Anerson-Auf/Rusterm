use super::{Archive, LIMIT, Profile, Server};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, Deserializer, de::IgnoredAny};
use std::collections::{HashMap, HashSet};

pub(super) mod local;

#[cfg(test)]
mod tests;

// Inspect top-level keys without retaining credentials or other application data.
// An invalid Rusterm archive must never fall back to the bookmark reader.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Shape {
    #[serde(deserialize_with = "present")]
    format: bool,
    #[serde(deserialize_with = "present")]
    servers: bool,
    #[serde(deserialize_with = "present")]
    bookmarks: bool,
    #[serde(deserialize_with = "present")]
    host: bool,
}

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    IgnoredAny::deserialize(d)?;
    Ok(true)
}

fn decode<'de, T: Deserialize<'de>>(text: &'de str) -> Result<T> {
    serde_json::from_str(text).map_err(|_| anyhow::anyhow!(tr::server_file_invalid()))
}

#[derive(Deserialize)]
struct Export {
    bookmarks: Bookmarks,
    #[serde(default, rename = "bookmarkGroups")]
    groups: Vec<Group>,
}

// Reject oversized arrays before allocating one Bookmark per element.
struct Bookmarks(Vec<Bookmark>);

impl<'de> Deserialize<'de> for Bookmarks {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Rows;
        impl<'de> serde::de::Visitor<'de> for Rows {
            type Value = Bookmarks;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an array of bookmarks")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Bookmarks, A::Error> {
                let mut rows = vec![];
                while let Some(row) = seq.next_element()? {
                    rows.push(row);
                    if rows.len() > LIMIT {
                        while seq.next_element::<IgnoredAny>()?.is_some() {}
                        break;
                    }
                }
                Ok(Bookmarks(rows))
            }
        }
        d.deserialize_seq(Rows)
    }
}

#[derive(Deserialize, PartialEq, Eq, Hash)]
#[serde(untagged)]
enum Id {
    Text(String),
    Number(i64),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    id: Id,
    title: String,
    #[serde(default)]
    bookmark_ids: Vec<Id>,
    #[serde(default)]
    bookmark_group_ids: Vec<Id>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Bookmark {
    id: Option<Id>,
    #[serde(rename = "_id")]
    old_id: Option<Id>,
    #[serde(rename = "type")]
    kind: Option<String>,
    host: Option<String>,
    username: Option<String>,
    user: Option<String>,
    title: Option<String>,
    port: Option<Id>,
    enable_ssh: Option<bool>,
    connection_hoppings: Option<Vec<IgnoredAny>>,
    #[serde(deserialize_with = "configured")]
    proxy: bool,
    #[serde(deserialize_with = "configured")]
    proxy_command: bool,
}

fn configured<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let value = Option::<String>::deserialize(d)?.map(zeroize::Zeroizing::new);
    Ok(value.is_some_and(|s| !s.trim().is_empty()))
}

fn folders(groups: &[Group]) -> Result<HashMap<&Id, String>> {
    let mut parents = HashMap::new();
    let mut ids = HashSet::new();
    let mut members = HashMap::new();
    for g in groups {
        ensure!(ids.insert(&g.id), tr::server_file_invalid());
        for child in &g.bookmark_group_ids {
            ensure!(
                parents.insert(child, g).is_none(),
                tr::server_file_invalid()
            );
        }
    }
    for g in groups {
        let mut path = vec![];
        let mut current = Some(g);
        let mut bytes = 0;
        while let Some(group) = current {
            let name = group.title.trim();
            bytes += name.len() + 1;
            ensure!(
                path.len() < 32 && !path.iter().any(|(id, _)| *id == &group.id),
                tr::server_file_invalid()
            );
            ensure!(bytes <= 1024, tr::server_file_large());
            ensure!(
                !matches!(name, "" | "." | "..")
                    && !name.contains('/')
                    && !name.chars().any(char::is_control),
                tr::server_file_invalid()
            );
            path.push((&group.id, name));
            current = parents.get(&group.id).copied();
        }
        path.reverse();
        let folder = path
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
            .join("/");
        for id in &g.bookmark_ids {
            ensure!(members.len() < LIMIT, tr::server_file_large());
            ensure!(
                members.insert(id, folder.clone()).is_none(),
                tr::server_file_invalid()
            );
        }
    }
    Ok(members)
}

impl Bookmark {
    fn server(self, folder: String, fallback: &str) -> Option<Server> {
        let kind = self.kind.as_deref().unwrap_or_default().trim();
        if (!kind.is_empty()
            && !kind.eq_ignore_ascii_case("ssh")
            && !kind.eq_ignore_ascii_case("sftp"))
            || self.enable_ssh == Some(false)
            || self.proxy
            || self.proxy_command
            || self.connection_hoppings.is_some_and(|v| !v.is_empty())
        {
            return None;
        }
        let port = match self.port {
            None => 22,
            Some(Id::Text(s)) if s.trim().is_empty() => 22,
            Some(Id::Text(s)) => s.trim().parse::<u16>().ok()?,
            Some(Id::Number(n)) => u16::try_from(n).ok()?,
        };
        let host = self.host.as_deref()?.trim();
        let host = match host.split_once("://") {
            Some((scheme, address))
                if scheme.eq_ignore_ascii_case("sftp") || scheme.eq_ignore_ascii_case("ssh") =>
            {
                let address = address.strip_suffix('/').unwrap_or(address);
                if address.contains(['@', '/', '\\']) || address != address.trim() {
                    return None;
                }
                address
            }
            Some(_) => return None,
            None => host,
        };
        let host = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host);
        if host.contains(['?', '#'])
            || host.chars().any(char::is_control)
            || (host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err())
        {
            return None;
        }
        let user = [
            self.username.as_deref(),
            self.user.as_deref(),
            Some(fallback),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|u| !u.is_empty())?;
        let mut server = Server {
            options: Default::default(),
            name: self.title.unwrap_or_default(),
            folder,
            tags: vec![],
            favorite: false,
            color: None,
            profile: Profile {
                host: host.to_owned(),
                port,
                user: user.to_owned(),
                key: None,
            },
        };
        server.normalize().ok()?;
        Some(server)
    }
}

pub(super) fn json(text: &str, fallback: &str) -> Result<(Vec<Server>, usize)> {
    let data = if text.starts_with('[') {
        Export {
            bookmarks: decode(text)?,
            groups: vec![],
        }
    } else {
        let shape: Shape = decode(text)?;
        if shape.format || shape.servers {
            let file: Archive = decode(text)?;
            ensure!(file.format == 1, tr::server_file_invalid());
            return Ok((file.servers.into_iter().map(Server::from).collect(), 0));
        }
        if shape.bookmarks {
            decode(text)?
        } else {
            ensure!(shape.host, tr::server_file_invalid());
            Export {
                bookmarks: Bookmarks(vec![decode(text)?]),
                groups: vec![],
            }
        }
    };
    servers(data, fallback)
}

fn servers(data: Export, fallback: &str) -> Result<(Vec<Server>, usize)> {
    collect(data, fallback, |_| {})
}

pub(super) fn exported(
    text: &str,
    fallback: &str,
    accepted: impl FnMut(usize),
) -> Result<Option<(Vec<Server>, usize)>> {
    let shape: Shape = decode(text)?;
    if shape.format || shape.servers || !shape.bookmarks {
        return Ok(None);
    }
    collect(decode(text)?, fallback, accepted).map(Some)
}

fn collect(
    data: Export,
    fallback: &str,
    mut accepted: impl FnMut(usize),
) -> Result<(Vec<Server>, usize)> {
    let rows = data.bookmarks.0;
    let count = rows.len();
    ensure!(
        count <= LIMIT && data.groups.len() <= LIMIT,
        tr::server_file_large()
    );
    let folders = folders(&data.groups)?;
    let mut entries = vec![];
    let mut ids = HashSet::new();
    for row in &rows {
        if let Some(id) = row.id.as_ref().or(row.old_id.as_ref()) {
            ensure!(ids.insert(id), tr::server_file_invalid());
        }
    }
    for (index, row) in rows.into_iter().enumerate() {
        let folder = row
            .id
            .as_ref()
            .and_then(|id| folders.get(id))
            .or_else(|| row.old_id.as_ref().and_then(|id| folders.get(id)))
            .cloned()
            .unwrap_or_else(|| "Electerm".into());
        if let Some(server) = row.server(folder, fallback) {
            accepted(index);
            entries.push(server);
        }
    }
    let unsupported = count - entries.len();
    Ok((entries, unsupported))
}
