use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

pub struct TransferManager {
    capacity: Semaphore,
    servers: Mutex<HashMap<String, Weak<Semaphore>>>,
}

impl Default for TransferManager {
    fn default() -> Self {
        Self {
            capacity: Semaphore::new(4),
            servers: Mutex::default(),
        }
    }
}

pub struct Permit<'a> {
    _global: SemaphorePermit<'a>,
    _server: OwnedSemaphorePermit,
    _peer: Option<OwnedSemaphorePermit>,
}

impl TransferManager {
    fn server(&self, key: &str) -> Arc<Semaphore> {
        let mut servers = self.servers.lock().unwrap();
        if let Some(server) = servers.get(key).and_then(Weak::upgrade) {
            return server;
        }
        servers.retain(|_, server| server.strong_count() > 0);
        let server = Arc::new(Semaphore::new(2));
        servers.insert(key.into(), Arc::downgrade(&server));
        server
    }

    async fn take_host(
        server: Arc<Semaphore>,
        notify: &mut Option<impl FnOnce()>,
    ) -> Option<OwnedSemaphorePermit> {
        if let Ok(permit) = server.clone().try_acquire_owned() {
            return Some(permit);
        }
        if let Some(f) = notify.take() {
            f();
        }
        server.acquire_owned().await.ok()
    }

    /// Take the host slot first so a queue for one host cannot hold all global slots.
    pub async fn acquire(
        &self,
        host_key: &str,
        cancel: &CancellationToken,
        waiting: impl FnOnce(),
    ) -> Option<Permit<'_>> {
        self.acquire_for(host_key, None, cancel, waiting).await
    }

    /// Relays in opposite directions must reserve host slots in the same order.
    /// Two sessions on one host share a single reservation.
    pub async fn acquire_for(
        &self,
        host_key: &str,
        peer: Option<&str>,
        cancel: &CancellationToken,
        waiting: impl FnOnce(),
    ) -> Option<Permit<'_>> {
        let (first, second) = match peer {
            Some(other) if other < host_key => (other, Some(host_key)),
            Some(other) if other > host_key => (host_key, Some(other)),
            _ => (host_key, None),
        };
        let first = self.server(first);
        let mut notify = Some(waiting);
        let acquire = async {
            let host = Self::take_host(first, &mut notify).await?;
            let peer = match second {
                Some(key) => Some(Self::take_host(self.server(key), &mut notify).await?),
                None => None,
            };
            let global = match self.capacity.try_acquire() {
                Ok(slot) => slot,
                Err(_) => {
                    if let Some(f) = notify.take() {
                        f();
                    }
                    self.capacity.acquire().await.ok()?
                }
            };
            Some(Permit {
                _global: global,
                _server: host,
                _peer: peer,
            })
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            result = acquire => result,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Paused {
        done: u64,
        total: u64,
    },
    Running {
        done: u64,
        total: u64,
        bytes_per_second: Option<u64>,
    },
}

impl Progress {
    pub fn eta(self) -> Option<Duration> {
        let Self::Running {
            done,
            total,
            bytes_per_second: Some(rate),
        } = self
        else {
            return None;
        };
        if done >= total || rate == 0 {
            return None;
        }
        Some(Duration::from_secs((total - done).div_ceil(rate)))
    }
}

#[derive(Clone, Debug)]
pub struct Pause(tokio::sync::watch::Sender<bool>);

impl Default for Pause {
    fn default() -> Self {
        Self(tokio::sync::watch::channel(false).0)
    }
}

impl Pause {
    pub fn set(&self, paused: bool) {
        self.0.send_replace(paused);
    }

    pub fn requested(&self) -> bool {
        *self.0.borrow()
    }

    pub async fn until_resumed(&self) {
        let _ = self.0.subscribe().wait_for(|paused| !paused).await;
    }
}

#[derive(Default)]
pub struct Meter {
    samples: VecDeque<(Instant, u64)>,
}

impl Meter {
    pub fn update(&mut self, done: u64, total: u64) -> Progress {
        self.sample(Instant::now(), done, total)
    }

    fn sample(&mut self, now: Instant, done: u64, total: u64) -> Progress {
        const WINDOW: Duration = Duration::from_secs(5);
        if self.samples.back().is_some_and(|(_, count)| *count > done) {
            self.samples.clear();
        }
        while self.samples.len() >= 64
            || self
                .samples
                .get(1)
                .is_some_and(|(t, _)| now.duration_since(*t) >= WINDOW)
        {
            self.samples.pop_front();
        }
        let bytes_per_second = self.samples.front().and_then(|&(first, start)| {
            let elapsed = now.duration_since(first);
            if elapsed < Duration::from_millis(250) {
                return None;
            }
            let speed = u128::from(done - start) * 1_000_000_000 / elapsed.as_nanos();
            Some(u64::try_from(speed).unwrap_or(u64::MAX))
        });
        self.samples.push_back((now, done));
        Progress::Running {
            done,
            total,
            bytes_per_second,
        }
    }
}
