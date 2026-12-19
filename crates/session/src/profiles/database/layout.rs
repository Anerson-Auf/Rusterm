pub(super) mod portable;
use super::ProfileWriter;
use crate::Profile;
use anyhow::{Result, ensure};
pub use portable::{Folders, SavedTunnel, SavedWindow, WorkspaceFile};
use rusqlite::{Connection, OptionalExtension};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub tabs: Vec<Tab>,
    pub active: Option<usize>,
    pub pinned: usize,
    pub groups: Vec<Pane>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Tab {
    Local,
    Ssh {
        host: String,
        port: u16,
        user: String,
        server: Option<i64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        via: Vec<crate::Hop>,
        files: View,
        width: f32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        file_only: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    Terminal,
    Together,
    Files,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Pane {
    Tab(usize),
    Split {
        below: bool,
        ratio: f32,
        first: Box<Pane>,
        second: Box<Pane>,
    },
}

impl Pane {
    fn valid(&self, seen: &mut [bool], depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        match self {
            Self::Tab(index) => {
                depth > 0
                    && seen
                        .get_mut(*index)
                        .is_some_and(|used| !std::mem::replace(used, true))
            }
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => {
                (0.1..=0.9).contains(ratio)
                    && first.valid(seen, depth + 1)
                    && second.valid(seen, depth + 1)
            }
        }
    }
}

impl Tab {
    pub fn ssh(
        profile: &Profile,
        server: Option<i64>,
        files: View,
        width: f32,
        via: Vec<crate::Hop>,
        file_only: bool,
    ) -> Self {
        Self::Ssh {
            host: profile.host.clone(),
            port: profile.port,
            user: profile.user.clone(),
            server,
            via,
            files,
            width,
            file_only,
        }
    }
    fn check(&self) -> Result<()> {
        if let Self::Ssh {
            host,
            port,
            user,
            server,
            via,
            width,
            ..
        } = self
        {
            ensure!(
                host.len() <= 1024
                    && user.len() <= 1024
                    && !host.chars().any(char::is_control)
                    && server.is_none_or(|id| id > 0)
                    && (0.0..1.0).contains(width)
                    && *width > 0.,
                tr::bad_layout()
            );
            let destination = Profile {
                host: host.clone(),
                port: *port,
                user: user.clone(),
                key: None,
            };
            destination.validate()?;
            crate::Hop::validate(via, &destination)?;
        }
        Ok(())
    }
}

impl Layout {
    pub(super) fn check(&self) -> Result<()> {
        let n = self.tabs.len();
        ensure!(
            (1..=100).contains(&n) && self.pinned <= n && self.active.is_none_or(|index| index < n),
            tr::bad_layout()
        );
        let mut seen: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| {
                matches!(
                    tab,
                    Tab::Ssh {
                        file_only: true,
                        ..
                    }
                )
            })
            .collect();
        ensure!(
            self.groups.iter().all(|group| group.valid(&mut seen, 0)),
            tr::bad_layout()
        );
        self.tabs.iter().try_for_each(Tab::check)
    }
}

pub(super) fn read(db: &Connection) -> Result<Option<Layout>> {
    let payload:Option<Vec<u8>>=db.query_row(
        "SELECT CASE WHEN length(payload)<=262144 THEN payload ELSE X'' END FROM workspaces WHERE slot=1",[],
        |row|row.get(0),
    ).optional()?;
    payload
        .map(|bytes| {
            let layout: Layout = serde_json::from_slice(&bytes)?;
            layout.check()?;
            Ok(layout)
        })
        .transpose()
}

impl ProfileWriter {
    pub fn save_startup(&mut self, layout: Option<&Layout>) -> Result<()> {
        write(&self.db, layout)
    }
}

pub(super) fn write(db: &Connection, layout: Option<&Layout>) -> Result<()> {
    if let Some(layout) = layout {
        layout.check()?;
        let payload = serde_json::to_vec(layout)?;
        ensure!(payload.len() <= 262144, tr::bad_layout());
        db.execute(
            "INSERT INTO workspaces(slot,payload) VALUES(1,?1)
                 ON CONFLICT(slot) DO UPDATE SET payload=excluded.payload",
            [payload],
        )?;
    } else {
        db.execute("DELETE FROM workspaces WHERE slot=1", [])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
