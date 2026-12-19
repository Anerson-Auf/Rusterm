use super::Login;
use crate::{Hop, Profile, jumps::MAX_HOPS};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use std::{collections::BTreeMap, net::Ipv6Addr, sync::Arc};

#[derive(Clone)]
pub(super) struct Route {
    line: usize,
    entries: Arc<[Address]>,
}

struct Address {
    user: Option<String>,
    host: String,
    port: Option<u16>,
}

impl Address {
    fn parse(value: &str) -> Option<Self> {
        let (user, address) = if let Some((user, address)) = value.split_once('@') {
            if user.is_empty()
                || !user
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'))
            {
                return None;
            }
            (Some(user.to_owned()), address)
        } else {
            (None, value)
        };
        let (host, port) = if let Some(ip) = address.strip_prefix('[') {
            let (ip, rest) = ip.split_once(']')?;
            ip.parse::<Ipv6Addr>().ok()?;
            (
                ip,
                if rest.is_empty() {
                    None
                } else {
                    Some(rest.strip_prefix(':')?)
                },
            )
        } else {
            let (host, port) = address
                .split_once(':')
                .map_or((address, None), |(h, p)| (h, Some(p)));
            if host.is_empty()
                || host.eq_ignore_ascii_case("none")
                || host.starts_with('-')
                || !host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
            {
                return None;
            }
            (host, port)
        };
        let port = match port {
            None => None,
            Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => {
                Some(s.parse::<u16>().ok().filter(|p| *p != 0)?)
            }
            _ => return None,
        };
        Some(Self {
            user,
            host: host.to_ascii_lowercase(),
            port,
        })
    }
}

impl Route {
    pub(super) fn parse(value: &str, line: usize) -> Result<Self> {
        let mut entries = Vec::new();
        if !value.eq_ignore_ascii_case("none") {
            for part in value.split(',') {
                ensure!(entries.len() < MAX_HOPS, tr::server_config_line(line));
                entries.push(
                    Address::parse(part)
                        .ok_or_else(|| anyhow::anyhow!(tr::server_config_line(line)))?,
                );
            }
        }
        Ok(Self {
            line,
            entries: entries.into(),
        })
    }
}

pub(super) struct Routes<'a> {
    hosts: BTreeMap<String, Option<&'a Login>>,
    defaults: &'a Login,
    user: &'a str,
}

impl<'a> Routes<'a> {
    pub(super) fn new(
        hosts: &'a BTreeMap<String, Login>,
        defaults: &'a Login,
        user: &'a str,
    ) -> Self {
        let mut index = BTreeMap::new();
        for (alias, login) in hosts {
            // A case-insensitive lookup must never silently select one of two aliases.
            index
                .entry(alias.to_ascii_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(Some(login));
        }
        Self {
            hosts: index,
            defaults,
            user,
        }
    }

    pub(super) fn resolve(&self, login: &Login, target: &Profile) -> Result<Vec<Hop>> {
        let Some(route) = &login.route else {
            return Ok(Vec::new());
        };
        let path = self.expand(route, MAX_HOPS)?;
        Hop::validate(&path, target)
            .map_err(|_| anyhow::anyhow!(tr::server_config_line(route.line)))?;
        Ok(path)
    }

    fn expand(&self, route: &Route, remaining: usize) -> Result<Vec<Hop>> {
        let invalid = || anyhow::anyhow!(tr::server_config_line(route.line));
        ensure!(route.entries.len() <= remaining, invalid());
        let mut path = vec![];
        for (index, address) in route.entries.iter().enumerate() {
            let login = self
                .hosts
                .get(&address.host)
                .copied()
                .unwrap_or(Some(self.defaults))
                .ok_or_else(invalid)?;
            if let Some(parent) = &login.route {
                let prefix = self.expand(parent, remaining - 1)?;
                // Never drop or replace an alias's configured route in an explicit chain.
                if index == 0 {
                    path = prefix;
                } else {
                    ensure!(prefix.is_empty() || prefix == path, invalid());
                }
            }
            ensure!(path.len() < remaining, invalid());
            let user = address
                .user
                .as_deref()
                .or(login.user.as_deref())
                .unwrap_or(self.user);
            ensure!(!user.is_empty(), tr::server_user_missing());
            path.push(Hop {
                host: login
                    .host
                    .as_deref()
                    .unwrap_or(&address.host)
                    .to_ascii_lowercase(),
                user: user.to_owned(),
                port: address.port.or(login.port).unwrap_or(22),
            });
        }
        Ok(path)
    }
}
