use super::Session;
use rusterm_ssh_engine::SshSession;
pub use rusterm_ssh_engine::forwarding::{Error, Mode, Phase, Rule, Status, Tunnel};
use std::sync::{Arc, OnceLock, Weak};
use tokio::runtime::Handle;

#[derive(Default, Clone)]
pub(super) struct Link(Arc<OnceLock<(Handle, Weak<SshSession>)>>);

impl Link {
    pub fn attach(self, session: &Arc<SshSession>) {
        let _ = self.0.set((Handle::current(), Arc::downgrade(session)));
    }
}

impl Session {
    pub fn forward(&self, rule: Rule) -> Result<Tunnel, Error> {
        if self.stop.is_cancelled() {
            return Err(Error::Disconnected);
        }
        let (runtime, weak) = self.forwarding.0.get().ok_or(Error::Disconnected)?;
        let ssh = weak.upgrade().ok_or(Error::Disconnected)?;
        let _guard = runtime.enter();
        ssh.forward(rule)
    }
}
