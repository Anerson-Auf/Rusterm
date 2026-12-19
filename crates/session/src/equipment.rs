use crate::{Profile, Profiles};
use anyhow::{Context, Result, ensure};
use calamine::{Data, Reader, Xls, Xlsx};
use rusterm_i18n as tr;
use rusterm_ssh_engine::{
    AuthMethod, Config, KeepAliveConfig, SshError, SshSession, command::CommandTermination,
    output::BufferedSink,
};
use std::{
    collections::HashSet,
    io::{Cursor, Read},
    net::IpAddr,
    path::Path,
    time::Duration,
};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub mod history;
pub mod report;

pub const RETRY_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct Device {
    pub ip: IpAddr,
    pub name: String,
}

impl Device {
    pub fn profile(&self, user: &str) -> Profile {
        Profile {
            host: self.ip.to_string(),
            port: 22,
            user: user.to_string(),
            key: None,
        }
    }
}

#[derive(Default)]
struct Inventory {
    devices: Vec<Device>,
    ips: HashSet<IpAddr>,
}

impl Inventory {
    fn push_line(&mut self, row: usize, line: &str) -> Result<()> {
        let line = line.trim_matches(' ');
        // A space-separated label can contain commas or semicolons of its own.
        let separator = line.find([';', ',', '\t']).filter(|&i| {
            let first = line[..i].trim().trim_matches('"');
            !first.contains(char::is_whitespace) || first.eq_ignore_ascii_case("ip address")
        });
        let Some(i) = separator else {
            let (ip, name) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            return self.push(row, ip, name.trim().trim_matches('"'));
        };
        let delimiter = line.as_bytes()[i] as char;
        let field = line[i + 1..].trim_start_matches(' ');
        let Some(mut tail) = field.strip_prefix('"') else {
            return self.push(
                row,
                &line[..i],
                field.split(delimiter).next().unwrap_or_default(),
            );
        };

        let mut name = String::new();
        loop {
            let (part, rest) = tail
                .split_once('"')
                .with_context(|| tr::unclosed_name(row))?;
            name.push_str(part);
            if let Some(escaped) = rest.strip_prefix('"') {
                name.push('"');
                tail = escaped;
            } else {
                let rest = rest.trim_start_matches(' ');
                ensure!(
                    rest.is_empty() || rest.starts_with(delimiter),
                    tr::trailing_text(row)
                );
                return self.push(row, &line[..i], &name);
            }
        }
    }

    fn push(&mut self, row: usize, ip: &str, name: &str) -> Result<()> {
        let ip = ip.trim();
        let ip = ip
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(ip);
        if ip.is_empty() && name.trim().is_empty() {
            return Ok(());
        }
        if self.devices.is_empty()
            && matches!(
                ip.to_lowercase().as_str(),
                "ip" | "ip address" | "ip-адрес" | "адрес"
            )
        {
            return Ok(());
        }
        let ip = ip.parse::<IpAddr>().with_context(|| tr::invalid_ip(row))?;
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 200 && !name.chars().any(char::is_control),
            tr::invalid_device_name(row)
        );
        ensure!(self.ips.insert(ip), tr::duplicate_ip(row, ip));
        ensure!(self.devices.len() < 5000, tr::too_many_devices());
        self.devices.push(Device {
            ip,
            name: name.into(),
        });
        Ok(())
    }
}

pub fn import(path: &Path) -> Result<Vec<Device>> {
    const MAX: u64 = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX as usize, tr::inventory_size());
    let mut inventory = Inventory::default();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    match ext.as_str() {
        "xlsx" => {
            let archive = zip::ZipArchive::new(Cursor::new(&bytes)).context(tr::open_xlsx())?;
            ensure!(
                archive.len() <= 1024
                    && archive
                        .decompressed_size()
                        .is_some_and(|n| n <= 32 * 1024 * 1024),
                tr::workbook_size()
            );
            drop(archive);
            let mut book = Xlsx::new(Cursor::new(bytes)).context(tr::open_xlsx())?;
            let name = book
                .sheet_names()
                .into_iter()
                .next()
                .context(tr::no_sheets())?;
            let mut cells = book.worksheet_cells_reader(&name)?;
            let mut current = 0;
            let mut fields = [String::new(), String::new()];
            while let Some(cell) = cells.next_cell()? {
                let (row, col) = cell.get_position();
                if col > 1 {
                    continue;
                }
                if row != current {
                    inventory.push(current as usize + 1, &fields[0], &fields[1])?;
                    current = row;
                    fields = Default::default();
                }
                fields[col as usize] = Data::from(cell.get_value().clone()).to_string();
            }
            inventory.push(current as usize + 1, &fields[0], &fields[1])?;
        }
        "xls" => {
            let mut book = Xls::new(Cursor::new(bytes)).context(tr::open_xls())?;
            let sheet = book.worksheet_range_at(0).context(tr::no_sheets())??;
            let offset = sheet.start().unwrap_or_default().0 as usize;
            for (i, row) in sheet.rows().enumerate() {
                let cell = |i: usize| row.get(i).map(ToString::to_string).unwrap_or_default();
                inventory.push(offset + i + 1, &cell(0), &cell(1))?;
            }
        }
        "txt" | "csv" | "tsv" => {
            let encoding = encoding_rs::Encoding::for_bom(&bytes)
                .map(|p| p.0)
                .unwrap_or_else(|| {
                    if std::str::from_utf8(&bytes).is_ok() {
                        encoding_rs::UTF_8
                    } else {
                        encoding_rs::WINDOWS_1251
                    }
                });
            let (text, _, errors) = encoding.decode(&bytes);
            ensure!(!errors, tr::use_utf8());
            for (i, line) in text.lines().enumerate() {
                inventory.push_line(i + 1, line)?;
            }
        }
        _ => anyhow::bail!(tr::inventory_type()),
    }
    ensure!(!inventory.devices.is_empty(), tr::empty_inventory());
    Ok(inventory.devices)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Status {
    Pending,
    Connecting,
    Offline,
    Untrusted,
    ChangedKey,
    AuthFailed,
    HandshakeFailed,
    CommandFailed(usize, u32),
    ExecRejected(usize),
    Executing(usize),
    Uncertain(usize),
    Checked,
}

impl Status {
    pub fn label(self) -> String {
        match self {
            Self::Pending => tr::pending(),
            Self::Connecting => tr::device_connecting(),
            Self::Offline => tr::offline(),
            Self::Untrusted => tr::untrusted(),
            Self::ChangedKey => tr::key_changed(),
            Self::AuthFailed => tr::auth_failed(),
            Self::HandshakeFailed => tr::handshake_failed(),
            Self::CommandFailed(i, code) => return tr::command_failed(i, code),
            Self::ExecRejected(i) => return tr::command_rejected(i),
            Self::Executing(i) => return tr::command_number(i),
            Self::Uncertain(i) => return tr::check_command(i),
            Self::Checked => tr::checked(),
        }
        .into()
    }
    pub fn blocks_run(self) -> bool {
        matches!(
            self,
            Self::ChangedKey
                | Self::AuthFailed
                | Self::HandshakeFailed
                | Self::CommandFailed(..)
                | Self::ExecRejected(_)
                | Self::Uncertain(_)
        )
    }

    pub fn eligible(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Offline | Self::Untrusted | Self::AuthFailed
        )
    }
}

pub struct Check {
    pub index: usize,
    profile: Profile,
    pin: String,
}

impl Check {
    pub fn new(index: usize, profile: Profile, profiles: &Profiles) -> Option<Self> {
        if profile.key.is_some()
            || profile.host.parse::<IpAddr>().is_err()
            || profile.validate().is_err()
        {
            return None;
        }
        let pin = profiles.equipment_pin(&profile)?;
        Some(Self {
            index,
            profile,
            pin,
        })
    }
}

type Updates = tokio::sync::mpsc::Sender<(usize, Status)>;

struct Progress<'a> {
    updates: &'a Updates,
    journal: Option<history::Journal>,
}

impl Progress<'_> {
    async fn send(&mut self, index: usize, status: Status) -> Result<()> {
        // Commit the command number before exec. After a crash it requires manual review.
        if let Some(journal) = self.journal.take() {
            self.journal = Some(
                tokio::task::spawn_blocking(move || {
                    journal.record(index, status)?;
                    anyhow::Ok(journal)
                })
                .await??,
            );
        }
        self.updates.send((index, status)).await?;
        Ok(())
    }
}

async fn check(
    job: &Check,
    password: &str,
    commands: &[String],
    progress: &mut Progress<'_>,
    stop: &CancellationToken,
) -> Result<Status> {
    let cfg = Config {
        host: job.profile.host.clone(),
        port: job.profile.port,
        username: job.profile.user.clone(),
        fingerprint: Some(job.pin.clone()),
        connect_timeout: Duration::from_secs(8),
        auth_timeout: Duration::from_secs(12),
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(20),
            max_attempts: 2,
        },
        auth: || AuthMethod::WithPassword {
            password: password.into(),
        },
    };
    let session = match SshSession::connect(cfg).await {
        Ok(session) => session,
        Err(error) if error.is_network_connect_error() => return Ok(Status::Offline),
        Err(SshError::ConnectionFailed(_)) => return Ok(Status::HandshakeFailed),
        Err(SshError::HostKeyChanged { .. } | SshError::UnknownHost(_)) => {
            return Ok(Status::ChangedKey);
        }
        Err(_) => return Ok(Status::AuthFailed),
    };
    for (i, command) in commands.iter().enumerate() {
        progress.send(job.index, Status::Executing(i + 1)).await?;
        let mut output = BufferedSink::with_limit(256 * 1024);
        let result = timeout(
            Duration::from_secs(30),
            session.call_stream(command, stop.clone(), &mut output),
        )
        .await;
        let Ok(Ok(done)) = result else {
            return Ok(Status::Uncertain(i + 1));
        };
        if done.success() {
            continue;
        }
        return Ok(match (&done.termination, done.exit_status()) {
            (CommandTermination::CommandRejected, _) => Status::ExecRejected(i + 1),
            (CommandTermination::Completed, Some(code)) if code != 0 => {
                Status::CommandFailed(i + 1, code)
            }
            _ => Status::Uncertain(i + 1),
        });
    }
    Ok(Status::Checked)
}

pub async fn run(
    jobs: Vec<Check>,
    password: String,
    commands: Vec<String>,
    updates: Updates,
    stop: CancellationToken,
) {
    let _ = drive(
        jobs,
        Zeroizing::new(password),
        commands,
        updates,
        stop,
        None,
    )
    .await;
}

pub async fn run_recorded(
    jobs: Vec<Check>,
    password: String,
    commands: Vec<String>,
    updates: Updates,
    stop: CancellationToken,
    history: history::History,
    snapshot: history::Snapshot,
) -> Result<String> {
    let password = Zeroizing::new(password);
    ensure!(
        !password.is_empty() && !commands.is_empty(),
        tr::missing_credentials()
    );
    snapshot.validate(&jobs)?;
    let (journal, revision) =
        tokio::task::spawn_blocking(move || history.begin(snapshot)).await??;
    drive(jobs, password, commands, updates, stop, Some(journal)).await?;
    Ok(revision)
}

async fn drive(
    mut jobs: Vec<Check>,
    password: Zeroizing<String>,
    commands: Vec<String>,
    updates: Updates,
    stop: CancellationToken,
    journal: Option<history::Journal>,
) -> Result<()> {
    if password.is_empty() || commands.is_empty() {
        return Ok(());
    }
    let mut progress = Progress {
        updates: &updates,
        journal,
    };
    let rounds = async {
        while !jobs.is_empty() {
            let mut retry = Vec::new();
            for (index, job) in jobs.into_iter().enumerate() {
                if index != 0 {
                    sleep(Duration::from_secs(2)).await;
                }
                progress.send(job.index, Status::Connecting).await?;
                let status = check(&job, &password, &commands, &mut progress, &stop).await?;
                progress.send(job.index, status).await?;
                match status {
                    Status::Offline => retry.push(job),
                    Status::Checked => {}
                    _ => return Ok(()),
                }
            }
            jobs = retry;
            if !jobs.is_empty() {
                sleep(RETRY_INTERVAL).await;
            }
        }
        Ok(())
    };
    tokio::select! {biased; _=stop.cancelled()=>Ok(()), _=updates.closed()=>Ok(()), result=rounds=>result}
}
