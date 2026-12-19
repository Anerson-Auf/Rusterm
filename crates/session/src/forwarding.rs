use super::{Hop, Session};
use rusterm_ssh_engine::SshSession;
pub use rusterm_ssh_engine::forwarding::{Error, Mode, Phase, Rule, Status, Tunnel};
use std::sync::{Arc, OnceLock, Weak};
use tokio::runtime::Handle;

#[derive(Default, Clone)]
pub(super) struct Link(Arc<OnceLock<Transport>>);

pub(super) struct Transport {
    pub(super) runtime: Handle,
    pub(super) fingerprint: String,
    pub(super) events: async_channel::WeakSender<super::Event>,
    shell: bool,
    pub ssh: Weak<SshSession>,
    pub path: Vec<Hop>,
}

impl Link {
    pub(super) fn shell(&self) -> Option<&Transport> {
        self.0.get().filter(|link| link.shell)
    }

    pub(super) fn connected(&self) -> Option<&Transport> {
        self.0.get()
    }

    pub fn attach(
        self,
        session: &Arc<SshSession>,
        path: Vec<Hop>,
        shell: bool,
        events: &async_channel::Sender<super::Event>,
    ) {
        let _ = self.0.set(Transport {
            runtime: Handle::current(),
            shell,
            events: events.downgrade(),
            fingerprint: session.host_fingerprint().to_owned(),
            ssh: Arc::downgrade(session),
            path,
        });
    }
}

impl Session {
    pub fn verified_fingerprint(&self) -> Option<&str> {
        self.forwarding
            .0
            .get()
            .map(|link| link.fingerprint.as_str())
    }

    pub fn forward(&self, rule: Rule) -> Result<Tunnel, Error> {
        if self.stop.is_cancelled() {
            return Err(Error::Disconnected);
        }
        let link = self.forwarding.shell().ok_or(Error::Disconnected)?;
        let ssh = link.ssh.upgrade().ok_or(Error::Disconnected)?;
        let _guard = link.runtime.enter();
        ssh.forward(rule)
    }
}
