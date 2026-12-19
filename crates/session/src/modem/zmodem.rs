use super::{MAX_SIZE, Progress};
use anyhow::{Result, bail, ensure};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

mod frame;
use frame::{END, MORE, QUERY, WAIT};

const ZRQINIT: u8 = 0;
const ZRINIT: u8 = 1;
const ZSINIT: u8 = 2;
const ZACK: u8 = 3;
const ZFILE: u8 = 4;
const ZFIN: u8 = 8;
const ZRPOS: u8 = 9;
const ZDATA: u8 = 10;
const ZEOF: u8 = 11;
// CANFDX and CANOVIO. Omitting CANFC32 negotiates CRC-16 in both directions.
const CAPABILITIES: u32 = 0x03000000;

pub(super) async fn upload(
    wire: &mut (impl AsyncRead + AsyncWrite + Unpin),
    name: &str,
    file: &mut (impl AsyncRead + Unpin),
    size: u64,
    progress: &Progress,
) -> Result<()> {
    let (ZRINIT, options) = frame::read(wire).await? else {
        bail!("Expected ZRINIT")
    };
    let limit = (options & 0xffff) as usize;
    let chunk = if limit == 0 { 1024 } else { limit.min(1024) };
    let mut buffer = frame::header(ZFILE, 0x01000000);
    let meta = format!("{name}\0{size} 0 100600 0 1 {size}\0");
    frame::append(&mut buffer, meta.as_bytes(), WAIT);
    wire.write_all(&buffer).await?;
    ensure!(
        frame::read(wire).await? == (ZRPOS, 0),
        "Receiver rejected file"
    );
    let mut bytes = [0; 1024];
    let mut done = 0;
    loop {
        buffer = frame::header(ZDATA, done as u32);
        loop {
            let n = ((size - done) as usize).min(chunk);
            file.read_exact(&mut bytes[..n]).await?;
            done += n as u64;
            let end = if done == size {
                END
            } else if limit > 0 || options & 0x01000000 == 0 {
                WAIT
            } else {
                MORE
            };
            frame::append(&mut buffer, &bytes[..n], end);
            wire.write_all(&buffer).await?;
            buffer.clear();
            progress.update(done, size);
            if end == END {
                break;
            }
            if end == WAIT {
                ensure!(
                    frame::read(wire).await? == (ZACK, done as u32),
                    "Missing acknowledgement"
                );
                break;
            }
        }
        if done == size {
            break;
        }
    }
    wire.write_all(&frame::header(ZEOF, size as u32)).await?;
    ensure!(frame::read(wire).await?.0 == ZRINIT, "Missing receipt");
    frame::reply(wire, ZFIN, 0).await?;
    ensure!(frame::read(wire).await?.0 == ZFIN, "Session not finished");
    wire.write_all(b"OO").await?;
    Ok(())
}

pub(super) async fn download(
    wire: &mut (impl AsyncRead + AsyncWrite + Unpin),
    name: &str,
    file: &mut (impl AsyncWrite + Unpin),
    progress: &Progress,
) -> Result<()> {
    let mut kind = frame::read(wire).await?.0;
    if kind == ZRQINIT {
        frame::reply(wire, ZRINIT, CAPABILITIES).await?;
        kind = frame::read(wire).await?.0;
    }
    if kind == ZSINIT {
        let (_, end) = frame::packet(wire).await?;
        ensure!(end == WAIT, "Invalid ZSINIT");
        frame::reply(wire, ZACK, 1).await?;
        kind = frame::read(wire).await?.0;
    }
    ensure!(kind == ZFILE, "Expected one file");
    let (meta, end) = frame::packet(wire).await?;
    let Some((sent, attrs)) = std::str::from_utf8(&meta)?.split_once('\0') else {
        bail!("Missing file name")
    };
    ensure!(end == WAIT && sent == name, "Unexpected file");
    let size = attrs
        .split([' ', '\0'])
        .next()
        .unwrap_or("")
        .parse::<u64>()?;
    ensure!(size <= MAX_SIZE, "File exceeds size limit");
    frame::reply(wire, ZRPOS, 0).await?;
    let mut done = 0;
    let mut empty = 0;
    loop {
        let (kind, position) = frame::read(wire).await?;
        ensure!(u64::from(position) == done, "Incorrect offset");
        if kind == ZEOF {
            break;
        }
        ensure!(kind == ZDATA, "Expected ZDATA");
        loop {
            let (block, end) = frame::packet(wire).await?;
            if block.is_empty() {
                empty += 1;
                ensure!(empty <= 16, "Too many empty blocks");
            }
            done += block.len() as u64;
            ensure!(done <= size, "Too much data");
            file.write_all(&block).await?;
            progress.update(done, size);
            if matches!(end, QUERY | WAIT) {
                frame::reply(wire, ZACK, done as u32).await?;
            }
            if matches!(end, END | WAIT) {
                break;
            }
        }
    }
    ensure!(done == size, "Short transfer");
    file.flush().await?;
    frame::reply(wire, ZRINIT, CAPABILITIES).await?;
    ensure!(
        frame::read(wire).await?.0 == ZFIN,
        "Unexpected additional file"
    );
    frame::reply(wire, ZFIN, 0).await?;
    let mut end = [0; 2];
    wire.read_exact(&mut end).await?;
    ensure!(&end == b"OO", "Session not finished");
    Ok(())
}

#[cfg(test)]
mod tests;
