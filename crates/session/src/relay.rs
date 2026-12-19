use super::{Event, Session, forwarding};
use anyhow::{Context, Result};
use rusterm_i18n as tr;
use rusterm_sftp_engine::{Conflict, CopyOutcome, Entry, Files, Monitor};
use tokio_util::sync::CancellationToken;

pub struct Relay {
    pub item: Entry,
    pub directory: String,
    pub peer: SftpPeer,
}

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Refresh {
    link: forwarding::Link,
    directory: String,
    changed: AtomicBool,
}

impl Drop for Refresh {
    fn drop(&mut self) {
        if self.changed.load(Ordering::Acquire)
            && let Some(tx) = self.link.connected().and_then(|link| link.events.upgrade())
        {
            let _ = tx.try_send(Event::DirectoryChanged(self.directory.clone()));
        }
    }
}

#[derive(Clone)]
pub struct SftpPeer {
    refresh: Option<Arc<Refresh>>,
    link: forwarding::Link,
    pub(super) stop: CancellationToken,
}

impl Session {
    /// Capture the authenticated connection. A later reconnect creates a different link.
    pub fn sftp_peer(&self) -> Option<SftpPeer> {
        let link = self.forwarding.connected()?;
        if self.stop.is_cancelled() || link.ssh.strong_count() == 0 {
            return None;
        }
        Some(SftpPeer {
            refresh: None,
            link: self.forwarding.clone(),
            stop: self.stop.clone(),
        })
    }
}

impl SftpPeer {
    pub fn batch(mut self, directory: String) -> Self {
        self.refresh = Some(Arc::new(Refresh {
            link: self.link.clone(),
            directory,
            changed: AtomicBool::new(false),
        }));
        self
    }

    pub fn label(&self) -> String {
        self.link
            .connected()
            .and_then(|link| link.path.last())
            .map_or_else(String::new, |hop| hop.label())
    }
    pub(super) fn fingerprint(&self) -> Option<String> {
        self.link.connected().map(|link| link.fingerprint.clone())
    }
}

impl Relay {
    pub(super) async fn run(
        self,
        from: &Files,
        source: &str,
        cancel: &CancellationToken,
        policy: Conflict,
        progress: impl Monitor,
    ) -> Result<CopyOutcome> {
        let link = self.peer.link.connected().context(tr::session_closed())?;
        let ssh = link.ssh.upgrade().context(tr::session_closed())?;
        let to = tokio::select! {
            biased;
            _=cancel.cancelled()=>anyhow::bail!(tr::transfer_cancelled()),
            _=self.peer.stop.cancelled()=>anyhow::bail!(tr::session_closed()),
            result=Files::connect(&ssh)=>result?,
        };
        let copy = from.relay(
            source,
            &self.item,
            (&to, &self.directory),
            cancel,
            policy,
            progress,
        );
        tokio::pin!(copy);
        let outcome = tokio::select! {
            biased;
            result=&mut copy=>result,
            _=self.peer.stop.cancelled()=>{
                cancel.cancel();
                copy.await
            }
        };
        if !matches!(outcome, Ok(CopyOutcome::Skipped)) {
            if let Some(refresh) = &self.peer.refresh {
                refresh.changed.store(true, Ordering::Release);
            } else if let Some(tx) = link.events.upgrade() {
                let _ = tx.try_send(Event::DirectoryChanged(self.directory.clone()));
            }
        }
        outcome
    }
}
