use super::{Hop, Session};
use rusterm_ssh_engine::SshSession;
pub use rusterm_ssh_engine::forwarding::{Error, Mode, Phase, Rule, Status, Tunnel};
use std::sync::{Arc, OnceLock, Weak};
use tokio::runtime::Handle;

#[derive(Default, Clone)]
pub(super) struct Link(pub(super) Arc<OnceLock<Transport>>);

pub(super) struct Transport {
    runtime: Handle,
    pub ssh: Weak<SshSession>,
    pub path: Vec<Hop>,
}

impl Link {
    pub fn attach(self, session: &Arc<SshSession>, path: Vec<Hop>) {
        let _ = self.0.set(Transport {
            runtime: Handle::current(),
            ssh: Arc::downgrade(session),
            path,
        });
    }
}

impl Session {
    pub fn forward(&self, rule: Rule) -> Result<Tunnel, Error> {
        if self.stop.is_cancelled() {
            return Err(Error::Disconnected);
        }
        let link = self.forwarding.0.get().ok_or(Error::Disconnected)?;
        let ssh = link.ssh.upgrade().ok_or(Error::Disconnected)?;
        let _guard = link.runtime.enter();
        ssh.forward(rule)
    }
}
