use super::{Layout, Tab, tr};
use crate::forwarding::{Mode, Rule};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(remote = "Mode")]
enum SavedMode {
    Local { host: String, port: u16 },
    Remote { port: u16 },
    Socks5,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(remote = "Rule", deny_unknown_fields)]
struct SavedRule {
    listen: u16,
    #[serde(with = "SavedMode")]
    mode: Mode,
}

pub(in crate::profiles::database) mod presets {
    use super::*;
    use serde::{Deserializer, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(transparent)]
    struct Stored(#[serde(with = "SavedRule")] Rule);

    pub fn serialize<S: Serializer>(rules: &[Rule], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(rules.iter().cloned().map(Stored))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Rule>, D::Error> {
        Vec::<Stored>::deserialize(d).map(|items| items.into_iter().map(|r| r.0).collect())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedTunnel {
    pub tab: usize,
    #[serde(with = "SavedRule")]
    pub rule: Rule,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(Clone, Default)]
pub struct Folders {
    pub local: Option<String>,
    pub remote: Option<String>,
}

impl Folders {
    pub fn valid(&self) -> bool {
        let clean = |s: &str| {
            s.len() <= 4096
                && !s.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        };
        (self.local.is_some() || self.remote.is_some())
            && self.local.as_deref().is_none_or(|s| {
                let path = Path::new(s);
                clean(s)
                    && rusterm_sftp_engine::local::absolute(path)
                    && !path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
            })
            && self
                .remote
                .as_deref()
                .is_none_or(|s| clean(s) && s.starts_with('/') && !s.split('/').any(|p| p == ".."))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedWindow {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub folders: std::collections::BTreeMap<usize, Folders>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<SavedTunnel>,
    pub bounds: [f32; 4],
    pub layout: Layout,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceFile {
    pub windows: Vec<SavedWindow>,
}

impl WorkspaceFile {
    fn check(&self) -> Result<()> {
        ensure!((1..=12).contains(&self.windows.len()), tr::bad_layout());
        let mut total = 0;
        for window in &self.windows {
            let [x, y, width, height] = window.bounds;
            ensure!(
                x.abs() <= 65536.
                    && y.abs() <= 65536.
                    && (1.0..=16384.).contains(&width)
                    && (1.0..=16384.).contains(&height),
                tr::bad_layout()
            );
            window.layout.check()?;
            for (index, pair) in &window.folders {
                ensure!(
                    matches!(window.layout.tabs.get(*index), Some(Tab::Ssh { .. })) && pair.valid(),
                    tr::bad_layout()
                );
            }
            let mut counts = vec![0; window.layout.tabs.len()];
            for saved in &window.tunnels {
                ensure!(
                    matches!(
                        window.layout.tabs.get(saved.tab),
                        Some(Tab::Ssh {
                            file_only: false,
                            ..
                        })
                    ) && saved.rule.valid(),
                    tr::bad_layout()
                );
                counts[saved.tab] += 1;
                ensure!(counts[saved.tab] <= 8, tr::bad_layout());
            }
            total += window.layout.tabs.len();
        }
        ensure!(total <= 200, tr::bad_layout());
        Ok(())
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        self.check()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(bytes.len() <= LIMIT, tr::bad_layout());
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(path).map_err(|error| error.error)?;
        Ok(())
    }

    pub fn import(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), tr::bad_layout());
        let mut bytes = vec![];
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= LIMIT, tr::bad_layout());
        let value: Self = serde_json::from_slice(&bytes)?;
        value.check()?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_shell_tabs_can_restore_valid_tunnels() -> Result<()> {
        let rule = Rule {
            listen: 0,
            mode: Mode::Socks5,
        };
        let mut file = WorkspaceFile {
            windows: vec![SavedWindow {
                folders: Default::default(),
                tunnels: vec![SavedTunnel {
                    tab: 0,
                    rule: rule.clone(),
                }],
                bounds: [0., 0., 960., 640.],
                layout: Layout {
                    tabs: vec![Tab::Local],
                    active: Some(0),
                    pinned: 0,
                    groups: vec![],
                },
            }],
        };
        assert!(file.check().is_err());
        file.windows[0].layout.tabs[0] = Tab::ssh(
            &crate::Profile {
                host: "db.example".into(),
                port: 22,
                user: "ops".into(),
                key: None,
            },
            None,
            crate::layout::View::Terminal,
            0.5,
            vec![],
            false,
        );
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("db.json");
        let pair = Folders {
            remote: Some("/srv/../etc".into()),
            local: None,
        };
        file.windows[0].folders.insert(0, pair);
        assert!(file.check().is_err());
        file.windows[0].folders.get_mut(&0).unwrap().remote = Some("/srv/db".into());
        file.export(&path)?;
        let mut saved = WorkspaceFile::import(&path)?;
        assert_eq!(
            saved.windows[0].folders[&0].remote.as_deref(),
            Some("/srv/db")
        );
        assert_eq!(saved.windows[0].tunnels[0].rule, rule);
        saved.windows[0].tunnels[0].rule.mode = Mode::Remote { port: 8080 };
        assert!(saved.check().is_err());
        saved.windows[0].tunnels[0].tab = usize::MAX;
        assert!(saved.check().is_err());
        Ok(())
    }

    #[test]
    fn named_layouts_do_not_overwrite_files_or_accept_commands() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("night.json");
        let window = || SavedWindow {
            folders: Default::default(),
            tunnels: Vec::new(),
            bounds: [-1200., 0., 900., 650.],
            layout: Layout {
                tabs: vec![Tab::Local],
                active: Some(0),
                pinned: 1,
                groups: vec![],
            },
        };
        let saved = WorkspaceFile {
            windows: vec![window(), window()],
        };
        saved.export(&path)?;
        assert!(saved.export(&path).is_err());
        let mut restored = WorkspaceFile::import(&path)?;
        assert_eq!(restored.windows.len(), 2);
        let mut json = serde_json::to_value(&restored)?;
        json["windows"][0]["command"] = "run".into();
        std::fs::write(&path, serde_json::to_vec(&json)?)?;
        assert!(WorkspaceFile::import(&path).is_err());
        restored.windows[1].layout.active = Some(2);
        assert!(restored.check().is_err());
        assert!(
            WorkspaceFile {
                windows: (0..13).map(|_| window()).collect()
            }
            .check()
            .is_err()
        );
        Ok(())
    }
}
