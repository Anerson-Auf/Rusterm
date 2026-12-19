//! Opt-in Linux statistics on dedicated, short-lived SSH exec channels.
use crate::{Session, SessionId};
use rusterm_ssh_engine::{SshSession, output::BufferedSink};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

const QUERY: &str = "head -n 1 /proc/stat && cat /proc/meminfo /proc/net/dev && LC_ALL=C df -Pk / && { printf 'uptime '; cat /proc/uptime; LC_ALL=C df -lPk 2>/dev/null | head -n 65; }";
const PROCESS_QUERY: &str = " && { echo processes; LC_ALL=C ps -eo pid=,pcpu=,rss=,comm= --sort=-pcpu 2>/dev/null | head -n 25; }";
const INTERVAL: Duration = Duration::from_secs(3);
const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_OUTPUT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub total: u64,
}

impl Usage {
    pub fn percent(self) -> u8 {
        (u128::from(self.used) * 100 / u128::from(self.total.max(1))).min(100) as u8
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail {
    Mount(String, Usage),
    Interface(String, Option<(u64, u64)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub cpu: String,
    pub rss: u64,
    pub name: String,
}

impl Process {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_ascii_whitespace();
        let pid = fields.next()?.parse::<u32>().ok().filter(|n| *n > 0)?;
        let cpu = fields.next()?;
        let percent = cpu.parse::<f32>().ok()?;
        let rss = kib(fields.next()?)?;
        let name = fields.collect::<Vec<_>>().join(" ");
        (safe_label(&name) && cpu.len() <= 12 && percent.is_finite() && percent >= 0.).then(|| {
            Self {
                pid,
                cpu: cpu.into(),
                rss,
                name,
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub history: Arc<[Load]>,
    pub processes: Arc<[Process]>,
    pub uptime: Option<u64>,
    pub details: Arc<[Detail]>,
    pub cpu: Option<u8>,
    pub memory: Usage,
    pub root: Usage,
    pub network: Option<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    Waiting,
    Live(Stats),
    Unavailable,
}

pub const SAMPLES: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load {
    pub cpu: Option<u8>,
    pub memory: u8,
}

#[derive(Default)]
struct History(std::collections::VecDeque<Load>);

impl History {
    fn append(&mut self, stats: &mut Stats) {
        if self.0.len() == SAMPLES {
            self.0.pop_front();
        }
        self.0.push_back(Load {
            cpu: stats.cpu,
            memory: stats.memory.percent(),
        });
        stats.history = self.0.iter().copied().collect();
    }
}

pub struct Monitor {
    pub include_processes: bool,
    pub session: SessionId,
    stop: CancellationToken,
    sample: watch::Receiver<Reading>,
}

impl Monitor {
    pub fn reading(&self) -> Reading {
        self.sample.borrow().clone()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Session {
    /// Start a new sampling lifetime for this verified shell only.
    pub fn monitor_linux(&self) -> Option<Monitor> {
        self.monitor_linux_with_processes(false)
    }

    pub fn monitor_linux_with_processes(&self, include_processes: bool) -> Option<Monitor> {
        let link = self.forwarding.shell()?;
        if self.stop.is_cancelled() || link.ssh.upgrade().is_none() {
            return None;
        }
        let stop = self.stop.child_token();
        let (send, sample) = watch::channel(Reading::Waiting);
        link.runtime.spawn(poll(
            link.ssh.clone(),
            stop.clone(),
            send,
            include_processes,
        ));
        Some(Monitor {
            include_processes,
            session: self.id,
            stop,
            sample,
        })
    }
}

async fn read(ssh: &SshSession, stop: &CancellationToken, query: &str) -> Option<Snapshot> {
    let token = stop.child_token();
    let mut sink = BufferedSink::with_limit(MAX_OUTPUT);
    {
        let request = ssh.call_stream(query, token.clone(), &mut sink);
        tokio::pin!(request);
        let done = tokio::select! {
            biased;
            _ = tokio::time::sleep(TIMEOUT) => {
                token.cancel();
                let _ = request.await;
                return None;
            }
            result = &mut request => result.ok()?,
        };
        if !done.success() || stop.is_cancelled() {
            return None;
        }
    }
    let (stdout, _) = sink.into_parts();
    Snapshot::parse(std::str::from_utf8(&stdout).ok()?)
}

async fn poll(
    ssh: Weak<SshSession>,
    stop: CancellationToken,
    send: watch::Sender<Reading>,
    include_processes: bool,
) {
    let mut query = QUERY.to_owned();
    if include_processes {
        query.push_str(PROCESS_QUERY);
    }
    let mut previous = None;
    let mut history = History::default();
    while !stop.is_cancelled() {
        let Some(session) = ssh.upgrade() else {
            break;
        };
        let Some(current) = read(&session, &stop, &query).await else {
            break;
        };
        drop(session);
        let mut stats = current.stats(previous.as_ref());
        history.append(&mut stats);
        if send.send(Reading::Live(stats)).is_err() {
            return;
        }
        previous = Some(current);
        tokio::select! {
            biased;
            _=stop.cancelled()=>return,
            _=tokio::time::sleep(INTERVAL)=>{}
        }
    }
    let _ = send.send(Reading::Unavailable);
}

struct Snapshot {
    processes: Arc<[Process]>,
    time: Instant,
    total: u64,
    idle: u64,
    memory: Usage,
    root: Usage,
    interfaces: BTreeMap<String, (u64, u64)>,
    uptime: Option<u64>,
    mounts: BTreeMap<String, Usage>,
}

fn kib(value: &str) -> Option<u64> {
    value.parse::<u64>().ok()?.checked_mul(1024)
}

fn safe_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 256
        && !label
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

fn mount(line: &str) -> Option<(String, Usage)> {
    let (info, name) = line.split_once("% /")?;
    if !safe_label(name) {
        return None;
    }
    let mut fields = info.split_ascii_whitespace().rev();
    fields.next()?.parse::<u64>().ok()?;
    fields.next()?.parse::<i64>().ok()?;
    let used = kib(fields.next()?)?;
    let total = kib(fields.next()?)?;
    (total > 0 && used <= total).then(|| (format!("/{name}"), Usage { used, total }))
}

impl Snapshot {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut cpu = lines.next()?.split_ascii_whitespace();
        if cpu.next()? != "cpu" {
            return None;
        }
        // guest and guest_nice are already included in user and nice.
        let mut total = 0u64;
        let mut idle = 0u64;
        for i in 0..8 {
            let ticks = cpu.next()?.parse::<u64>().ok()?;
            total = total.checked_add(ticks)?;
            if matches!(i, 3 | 4) {
                idle = idle.checked_add(ticks)?;
            }
        }
        let mut memory = None;
        let mut available = None;
        let mut root = None;
        let mut interfaces = BTreeMap::new();
        let mut uptime = None;
        let mut mounts = BTreeMap::new();
        let mut extra = false;
        let mut process_rows = false;
        let mut processes = Vec::new();
        let mut network = false;
        let mut header = false;
        for line in lines {
            if process_rows {
                if processes.len() < 25
                    && let Some(item) = Process::parse(line)
                    && !processes
                        .iter()
                        .any(|other: &Process| other.pid == item.pid)
                {
                    processes.push(item);
                }
            } else if extra && line == "processes" {
                process_rows = true;
            } else if let Some(value) = line.strip_prefix("uptime ") {
                extra = true;
                uptime = value.split('.').next().and_then(|s| s.parse().ok());
            } else if extra {
                if mounts.len() < 64
                    && let Some((name, usage)) = mount(line)
                {
                    mounts.insert(name, usage);
                }
            } else if let Some(value) = line.strip_prefix("MemTotal:") {
                memory = Some(kib(value.split_ascii_whitespace().next()?)?);
            } else if let Some(value) = line.strip_prefix("MemAvailable:") {
                available = Some(kib(value.split_ascii_whitespace().next()?)?);
            } else if line.starts_with("Inter-|") {
                network = true;
                header = true;
            } else if network && line.starts_with("Filesystem") {
                network = false;
            } else if network {
                if let Some((name, data)) = line.trim().rsplit_once(':') {
                    if name == "lo" || !safe_label(name) {
                        continue;
                    }
                    let mut fields = data.split_ascii_whitespace();
                    let rx = fields.next()?.parse().ok()?;
                    let tx = fields.nth(7)?.parse().ok()?;
                    interfaces.insert(name.to_owned(), (rx, tx));
                }
            } else if line.ends_with(" /") {
                let mut fields = line.split_ascii_whitespace().rev();
                if fields.next()? != "/" || !fields.next()?.ends_with('%') {
                    return None;
                }
                let _available = fields.next()?.parse::<u64>().ok()?;
                let used = kib(fields.next()?)?;
                let capacity = kib(fields.next()?)?;
                if capacity == 0 || used > capacity {
                    return None;
                }
                root = Some(Usage {
                    used,
                    total: capacity,
                });
            }
        }
        if !header || network {
            return None;
        }
        let memory = memory.filter(|&n| n > 0)?;
        let used = memory.checked_sub(available?)?;
        Some(Self {
            time: Instant::now(),
            total,
            idle,
            memory: Usage {
                used,
                total: memory,
            },
            root: root?,
            uptime,
            mounts,
            processes: processes.into(),
            interfaces,
        })
    }

    fn stats(&self, before: Option<&Self>) -> Stats {
        let cpu = before.and_then(|last| {
            let total = self.total.checked_sub(last.total).filter(|n| *n > 0)?;
            let busy = total.checked_sub(self.idle.checked_sub(last.idle)?)?;
            Some(Usage { used: busy, total }.percent())
        });
        let network = before.and_then(|last| {
            let elapsed = self.time.checked_duration_since(last.time)?.as_nanos();
            if elapsed == 0
                || self.interfaces.is_empty()
                || self.interfaces.len() != last.interfaces.len()
            {
                return None;
            }
            let mut rx = 0u64;
            let mut tx = 0u64;
            for (name, (received, sent)) in &self.interfaces {
                let (old_rx, old_tx) = last.interfaces.get(name)?;
                rx = rx.checked_add(received.checked_sub(*old_rx)?)?;
                tx = tx.checked_add(sent.checked_sub(*old_tx)?)?;
            }
            let rate = |n: u64| u64::try_from(u128::from(n) * 1_000_000_000 / elapsed).ok();
            Some((rate(rx)?, rate(tx)?))
        });
        let mounts = self
            .mounts
            .iter()
            .map(|(name, u)| Detail::Mount(name.clone(), *u));
        let links = self.interfaces.iter().map(|(name, (rx, tx))| {
            let rates = before.and_then(|last| {
                let elapsed = self.time.checked_duration_since(last.time)?.as_nanos();
                let (old_rx, old_tx) = last.interfaces.get(name)?;
                let rate = |n: u64| {
                    u64::try_from((u128::from(n) * 1_000_000_000).checked_div(elapsed)?).ok()
                };
                Some((
                    rate(rx.checked_sub(*old_rx)?)?,
                    rate(tx.checked_sub(*old_tx)?)?,
                ))
            });
            Detail::Interface(name.clone(), rates)
        });
        Stats {
            details: mounts.chain(links).collect(),
            processes: self.processes.clone(),
            history: Default::default(),
            uptime: self.uptime,
            cpu,
            network,
            memory: self.memory,
            root: self.root,
        }
    }
}
