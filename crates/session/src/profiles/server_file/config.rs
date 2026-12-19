use super::{Entry, LIMIT, Server};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use std::collections::BTreeMap;

mod jump;

#[derive(Default)]
struct Login {
    host: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    route: Option<jump::Route>,
}

impl Login {
    fn inherit(&mut self, defaults: &Self) {
        if self.host.is_none() {
            self.host.clone_from(&defaults.host);
        }
        if self.user.is_none() {
            self.user.clone_from(&defaults.user);
        }
        self.port = self.port.or(defaults.port);
        if self.route.is_none() {
            self.route.clone_from(&defaults.route);
        }
    }

    fn set(&mut self, key: &str, value: &str, line: usize) -> Result<()> {
        match key {
            "hostname" => {
                self.host.get_or_insert_with(|| value.to_owned());
            }
            "user" => {
                self.user.get_or_insert_with(|| value.to_owned());
            }
            "proxyjump" => {
                self.route.get_or_insert(jump::Route::parse(value, line)?);
            }
            "port" => {
                let port = value
                    .parse::<u16>()
                    .ok()
                    .filter(|&p| p > 0)
                    .ok_or_else(|| anyhow::anyhow!(tr::server_config_line(line)))?;
                self.port.get_or_insert(port);
            }
            _ => anyhow::bail!(tr::server_config_line(line)),
        }
        Ok(())
    }
}

fn words(text: &str, line: usize) -> Result<Vec<String>> {
    let mut args = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for ch in text.chars() {
        match ch {
            '"' => quoted = !quoted,
            '#' if !quoted => break,
            c if !quoted && c.is_whitespace() => {
                if !word.is_empty() {
                    ensure!(args.len() < LIMIT, tr::server_file_large());
                    args.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        args.push(word);
    }
    ensure!(!quoted && !args.is_empty(), tr::server_config_line(line));
    Ok(args)
}

fn finish_block(
    hosts: &mut BTreeMap<String, Login>,
    defaults: &mut Login,
    current: &mut Vec<String>,
    block: &mut Login,
) -> Result<()> {
    let values = std::mem::take(block);
    if current.is_empty() {
        defaults.inherit(&values);
    }
    for name in current.drain(..) {
        let entry = hosts.entry(name).or_default();
        entry.inherit(defaults);
        entry.inherit(&values);
        ensure!(hosts.len() <= LIMIT, tr::server_file_large());
    }
    Ok(())
}

pub(super) fn parse(text: &str, default_user: &str) -> Result<Vec<Server>> {
    let mut hosts = BTreeMap::<String, Login>::new();
    ensure!(default_user.len() <= 1024, tr::invalid_server());
    let mut defaults = Login::default();
    let mut block = Login::default();
    let mut current = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        let (key, rest) = raw.split_at(
            raw.find(|c: char| c.is_whitespace() || c == '=')
                .ok_or_else(|| anyhow::anyhow!(tr::server_config_line(line)))?,
        );
        let key = key.to_ascii_lowercase();
        let rest = rest.trim_start();
        let args = words(rest.strip_prefix('=').unwrap_or(rest), line)?;
        match key.as_str() {
            "host" => {
                finish_block(&mut hosts, &mut defaults, &mut current, &mut block)?;
                ensure!(args.len() <= LIMIT, tr::server_file_large());
                if args.len() == 1 && args[0] == "*" {
                    continue;
                }
                for name in args {
                    ensure!(
                        name.len() <= 1024
                            && !name.contains(['*', '?', '!', '%', '$', '\\', '/', '='])
                            && !name.chars().any(|c| c.is_whitespace() || c.is_control()),
                        tr::server_config_line(line)
                    );
                    current.push(name);
                }
            }
            "identityfile" | "identitiesonly" => continue,
            "hostname" | "port" | "user" | "proxyjump" => {
                ensure!(
                    args.len() == 1
                        && args[0].len() <= 1024
                        && !args[0].contains(['%', '$', '\\', '=']),
                    tr::server_config_line(line)
                );
                block.set(&key, &args[0], line)?;
            }
            _ => anyhow::bail!(tr::server_config_line(line)),
        }
    }
    finish_block(&mut hosts, &mut defaults, &mut current, &mut block)?;
    for login in hosts.values_mut() {
        login.inherit(&defaults);
    }
    let routes = jump::Routes::new(&hosts, &defaults, default_user);
    let mut entries = Vec::with_capacity(hosts.len());
    for (alias, login) in &hosts {
        let user = login
            .user
            .clone()
            .unwrap_or_else(|| default_user.to_owned());
        ensure!(!user.is_empty(), tr::server_user_missing());
        let entry = Entry {
            via: vec![],
            host: login.host.clone().unwrap_or_else(|| alias.clone()),
            name: alias.clone(),
            user,
            port: login.port.unwrap_or(22),
            folder: "OpenSSH".into(),
            tags: Vec::new(),
            color: None,
            favorite: false,
        };
        let mut server = Server::from(entry);
        server.options.via = routes.resolve(login, &server.profile)?;
        entries.push(server);
    }
    Ok(entries)
}
