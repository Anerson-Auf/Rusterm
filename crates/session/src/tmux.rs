use super::{Session, TmuxSession};
use rusterm_ssh_engine::output::BufferedSink;
use std::time::Duration;
use tokio::sync::oneshot;

const LIST: &str = "tmux list-sessions -F '#{session_name}'";

impl Session {
    /// Dropping the receiver cancels the listing without closing the interactive shell.
    pub fn list_tmux(&self) -> Option<oneshot::Receiver<Vec<TmuxSession>>> {
        let link = self.forwarding.shell()?;
        let ssh = link.ssh.upgrade()?;
        if self.stop.is_cancelled() {
            return None;
        }
        let stop = self.stop.child_token();
        let (mut send, receive) = oneshot::channel();
        link.runtime.spawn(async move {
            let mut sink = BufferedSink::with_limit(64 * 1024);
            {
                let request = ssh.call_stream(LIST, stop.clone(), &mut sink);
                tokio::pin!(request);
                let result = tokio::select! {
                    biased;
                    _=send.closed()=>None,
                    _=tokio::time::sleep(Duration::from_secs(8))=>None,
                    result=&mut request=>Some(result),
                };
                let Some(done) = result else {
                    stop.cancel();
                    let _ = request.await;
                    return;
                };
                if stop.is_cancelled() || !done.is_ok_and(|r| r.success()) {
                    return;
                }
            }
            let (stdout, _) = sink.into_parts();
            let Ok(text) = std::str::from_utf8(&stdout) else {
                return;
            };
            let mut rows: Vec<_> = text.lines().filter_map(TmuxSession::new).collect();
            rows.sort_unstable_by(|a, b| a.name().cmp(b.name()));
            rows.dedup();
            let _ = send.send(rows);
        });
        Some(receive)
    }
}
