use super::{CancellationToken, DisconnectReason, Event, InputReader, Sender, SessionState};
use anyhow::{Result, ensure};
use rusterm_terminal::Input;
use serial2::{CharSize, FlowControl, Parity, SerialPort, Settings, StopBits};
use std::io::{ErrorKind, Read, Write};
use std::time::Duration;
use tokio_util::bytes::Bytes;

pub const FRAMES: [&str; 6] = ["8N1", "7E1", "7O1", "8E1", "8O1", "8N2"];
pub const FLOW: [&str; 3] = ["None", "RTS/CTS", "XON/XOFF"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub device: String,
    pub baud: u32,
    pub frame: usize,
    pub flow: usize,
}

fn device_name(value: &str) -> bool {
    #[cfg(windows)]
    {
        value.strip_prefix("COM").is_some_and(|n| {
            !n.starts_with('0')
                && n.bytes().all(|v| v.is_ascii_digit())
                && n.parse::<u16>().is_ok_and(|v| v > 0)
        })
    }
    #[cfg(not(windows))]
    {
        value.strip_prefix("/dev/").is_some_and(|name| {
            name.len() <= 255
                && !name.is_empty()
                && !matches!(name, "." | "..")
                && !name.contains('/')
                && !name.chars().any(char::is_control)
        })
    }
}

pub fn ports() -> Result<Vec<String>> {
    let mut list = SerialPort::available_ports()?
        .into_iter()
        .filter_map(|s| s.into_os_string().into_string().ok())
        .filter(|s| device_name(s))
        .collect::<Vec<_>>();
    list.sort();
    list.dedup();
    Ok(list)
}

impl Config {
    pub fn valid(&self) -> bool {
        device_name(&self.device)
            && (50..=4_000_000).contains(&self.baud)
            && self.frame < FRAMES.len()
            && self.flow < FLOW.len()
    }

    pub fn label(&self) -> String {
        format!(
            "{}  {}  {}",
            self.device,
            self.baud,
            FRAMES.get(self.frame).unwrap_or(&"?")
        )
    }

    fn open(&self) -> Result<SerialPort> {
        ensure!(self.valid(), "Invalid serial settings");
        #[cfg(not(windows))]
        ensure!(ports()?.contains(&self.device), "Serial device not found");
        let mut port = SerialPort::open(&self.device, |mut s: Settings| {
            s.set_raw();
            s.set_baud_rate(self.baud)?;
            let frame = FRAMES[self.frame].as_bytes();
            s.set_char_size(if frame[0] == b'7' {
                CharSize::Bits7
            } else {
                CharSize::Bits8
            });
            s.set_parity(match frame[1] {
                b'E' => Parity::Even,
                b'O' => Parity::Odd,
                _ => Parity::None,
            });
            s.set_stop_bits(if frame[2] == b'2' {
                StopBits::Two
            } else {
                StopBits::One
            });
            s.set_flow_control(match self.flow {
                1 => FlowControl::RtsCts,
                2 => FlowControl::XonXoff,
                _ => FlowControl::None,
            });
            Ok(s)
        })?;
        port.set_read_timeout(Duration::from_millis(100))?;
        port.set_write_timeout(Duration::from_secs(2))?;
        Ok(port)
    }
}

pub(super) async fn run(
    config: Config,
    rx: InputReader,
    tx: Sender<Event>,
    cancel: CancellationToken,
) -> Result<DisconnectReason> {
    if cancel.is_cancelled() {
        return Ok(DisconnectReason::User);
    }
    let port = tokio::task::spawn_blocking(move || config.open()).await??;
    pump(port.try_clone()?, port, rx, tx, cancel).await
}

async fn pump<R: Read + Send + 'static, W: Write + Send + 'static>(
    mut read: R,
    mut write: W,
    mut rx: InputReader,
    tx: Sender<Event>,
    cancel: CancellationToken,
) -> Result<DisconnectReason> {
    tokio::select! {
        _=cancel.cancelled()=>return Ok(DisconnectReason::User),
        r=tx.send(Event::State(SessionState::Ready))=>if r.is_err(){return Ok(DisconnectReason::User)},
    }
    let stop = cancel.clone();
    let reader = tokio::task::spawn_blocking(move || -> Result<()> {
        let _done = stop.clone().drop_guard();
        let runtime = tokio::runtime::Handle::current();
        let mut buf = [0; 8192];
        while !stop.is_cancelled() {
            let size = match read.read(&mut buf) {
                Ok(0) => anyhow::bail!("Serial device disconnected"),
                Ok(n) => n,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::TimedOut | ErrorKind::Interrupted | ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let event = Event::Output(Bytes::copy_from_slice(&buf[..size]));
            if !runtime.block_on(async {
                tokio::select! {
                    _=stop.cancelled()=>false,
                    out=tx.send(event)=>out.is_ok(),
                }
            }) {
                break;
            }
        }
        Ok(())
    });
    let writer = tokio::task::spawn_blocking(move || -> Result<()> {
        let _done = cancel.clone().drop_guard();
        let runtime = tokio::runtime::Handle::current();
        while let Some(input) = runtime.block_on(rx.next()) {
            if let Input::Data(bytes) = input {
                for part in bytes.chunks(256) {
                    if cancel.is_cancelled() {
                        return Ok(());
                    }
                    write.write_all(part)?;
                }
            }
        }
        Ok(())
    });
    let (a, b) = tokio::join!(reader, writer);
    a??;
    b??;
    Ok(DisconnectReason::User)
}

#[cfg(test)]
mod tests;
