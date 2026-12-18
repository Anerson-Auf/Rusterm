use super::SshSession;
use std::time::Duration;
use tokio::{
    sync::watch,
    time::{Instant, sleep},
};

#[cfg(windows)]
mod suspend;

const HIDE_AFTER: Duration = Duration::from_secs(5);
const RESUME_GRACE: Duration = Duration::from_secs(15);

trait Resume {
    fn resumed(&mut self) -> impl Future<Output = ()> + Send;
}

#[cfg(not(windows))]
impl Resume for () {
    async fn resumed(&mut self) {
        std::future::pending().await
    }
}

pub(super) async fn watch_connection(
    session: &SshSession,
    interval: u16,
    timing: &watch::Sender<Option<Duration>>,
) {
    #[cfg(windows)]
    let resume = suspend::Clock::new();
    #[cfg(not(windows))]
    let resume = ();

    monitor(session, interval, timing, resume, RESUME_GRACE).await;
}

async fn monitor(
    session: &SshSession,
    interval: u16,
    timing: &watch::Sender<Option<Duration>>,
    mut resume: impl Resume,
    grace: Duration,
) {
    let delay = Duration::from_secs(u64::from(interval.max(15)));
    let deadline = sleep(grace);
    tokio::pin!(deadline);
    let mut checking = false;

    loop {
        let probe = session.ping();
        let hide = sleep(HIDE_AFTER);
        tokio::pin!(probe, hide);
        let mut hidden = false;
        let mut stale = false;
        let result = loop {
            tokio::select! {
                biased;
                _ = resume.resumed() => {
                    timing.send_replace(None);
                    stale = true;
                    checking = true;
                    deadline.as_mut().reset(Instant::now() + grace);
                }
                latency = &mut probe => break latency,
                _ = &mut deadline, if checking => return,
                _ = &mut hide, if !hidden => {
                    hidden = true;
                    timing.send_replace(None);
                }
            }
        };
        // Global SSH replies are ordered. Drain the pre-sleep request before
        // asking for a fresh reply under the same recovery deadline.
        if stale {
            continue;
        }
        if checking && result.is_none() {
            return;
        }
        if !hidden {
            timing.send_replace(result.filter(|rtt| *rtt <= HIDE_AFTER));
        }
        checking = tokio::select! {
            biased;
            _ = resume.resumed() => {
                timing.send_replace(None);
                deadline.as_mut().reset(Instant::now() + grace);
                true
            }
            _ = sleep(delay) => false,
        };
    }
}

#[cfg(test)]
mod tests;
