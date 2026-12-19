use crate::{Profile, Session};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use rusterm_ssh_engine::{SshError, SshSession};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};
use tokio_util::sync::CancellationToken;

pub(crate) const MAX_HOPS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hop {
    pub host: String,
    pub user: String,
    pub port: u16,
}

impl From<&Profile> for Hop {
    fn from(profile: &Profile) -> Self {
        Self {
            host: profile.host.to_ascii_lowercase(),
            port: profile.port,
            user: profile.user.clone(),
        }
    }
}

impl Hop {
    pub fn label(&self) -> String {
        format!("{}@[{}]:{}", self.user, self.host, self.port)
    }

    pub fn validate(path: &[Self], destination: &Profile) -> Result<()> {
        ensure!(path.len() <= MAX_HOPS, tr::jump_invalid());
        let target = Self::from(destination);
        for (i, hop) in path.iter().enumerate() {
            let distinct = |other: &Self| {
                other.port != hop.port || !other.host.eq_ignore_ascii_case(&hop.host)
            };
            ensure!(
                hop.host.len() <= 1024
                    && hop.user.len() <= 1024
                    && !hop.host.chars().chain(hop.user.chars()).any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                    && distinct(&target)
                    && path[..i].iter().all(distinct),
                tr::jump_invalid()
            );
            Profile {
                host: hop.host.clone(),
                port: hop.port,
                user: hop.user.clone(),
                key: None,
            }
            .validate()?;
        }
        Ok(())
    }
}

/// A live, verified parent. Keeping the route cannot keep its connection alive.
pub struct Gateway {
    path: Vec<Hop>,
    ssh: Weak<SshSession>,
    pub(crate) stop: CancellationToken,
}

impl Gateway {
    pub fn path(&self) -> &[Hop] {
        &self.path
    }

    pub(crate) fn connect(&self, target: &Profile) -> Result<Arc<SshSession>> {
        Hop::validate(&self.path, target)?;
        self.ssh
            .upgrade()
            .filter(|ssh| !self.stop.is_cancelled() && ssh.is_connected())
            .ok_or_else(|| SshError::JumpClosed.into())
    }
}

impl Session {
    pub fn gateway(&self) -> Option<Gateway> {
        let link = self.forwarding.0.get()?;
        if self.stop.is_cancelled()
            || link.path.len() > MAX_HOPS
            || !link.ssh.upgrade()?.is_connected()
        {
            return None;
        }
        Some(Gateway {
            path: link.path.clone(),
            ssh: link.ssh.clone(),
            stop: self.stop.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_loops_and_overlong_chains() {
        let target = Profile {
            host: "target".into(),
            port: 22,
            user: "user".into(),
            key: None,
        };
        let mut path = (1..=4)
            .map(|port| Hop {
                port,
                ..Hop::from(&target)
            })
            .collect::<Vec<_>>();
        assert!(Hop::validate(&path, &target).is_ok());
        path.push(Hop {
            port: 5,
            ..Hop::from(&target)
        });
        assert!(Hop::validate(&path, &target).is_err());
        path.pop();
        path[2].port = 1;
        path[2].user = "other".into();
        assert!(Hop::validate(&path, &target).is_err());
        path[2].port = 22;
        path[2].host = "TARGET".into();
        assert!(Hop::validate(&path, &target).is_err());
        path[2].host = "bad\u{202e}name".into();
        assert!(Hop::validate(&path, &target).is_err());
        assert!(Session::dormant().gateway().is_none());
    }
}
