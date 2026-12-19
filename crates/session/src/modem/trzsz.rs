use super::{Direction, MAX_SIZE, Progress};
use anyhow::{Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::{Compression, bufread::ZlibDecoder, write::ZlibEncoder};
use std::io::{Read, Write};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};

const BLOCK: usize = 64 * 1024;
const LINE: usize = 2 * BLOCK;

fn encode(data: &[u8]) -> Result<String> {
    let mut encoder = ZlibEncoder::new(vec![], Compression::fast());
    encoder.write_all(data)?;
    Ok(STANDARD.encode(encoder.finish()?))
}

fn decode(data: &str, limit: usize) -> Result<Vec<u8>> {
    ensure!(data.len() <= LINE, "Oversized message");
    let bytes = STANDARD.decode(data)?;
    let mut decoder = ZlibDecoder::new(bytes.as_slice());
    let mut out = vec![];
    (&mut decoder)
        .take(limit as u64 + 1)
        .read_to_end(&mut out)?;
    ensure!(
        out.len() <= limit && decoder.total_in() == bytes.len() as u64,
        "Invalid compressed data"
    );
    Ok(out)
}

struct Link<'a, T> {
    stream: &'a mut T,
    windows: bool,
}

impl<T: AsyncBufRead + AsyncWrite + Unpin> Link<'_, T> {
    async fn line(&mut self, limit: usize) -> Result<String> {
        let mut line = Vec::new();
        (&mut self.stream)
            .take(limit as u64 + 1)
            .read_until(b'\n', &mut line)
            .await?;
        ensure!(
            line.len() <= limit && line.last() == Some(&b'\n'),
            "Invalid frame length"
        );
        let text = std::str::from_utf8(&line)?.trim_end_matches(['\n', '\r']);
        Ok(text.strip_suffix('!').unwrap_or(text).to_owned())
    }
    async fn read(&mut self, tag: &str) -> Result<String> {
        let value = self.line(LINE).await?;
        let Some((kind, body)) = value.split_once(':') else {
            bail!("Invalid message")
        };
        ensure!(kind.strip_prefix('#') == Some(tag), "Unexpected message");
        Ok(body.to_owned())
    }
    async fn send(&mut self, tag: &str, text: &str) -> Result<()> {
        let end = if self.windows { "!\n" } else { "\n" };
        self.stream
            .write_all(format!("#{tag}:{text}{end}").as_bytes())
            .await?;
        self.stream.flush().await?;
        Ok(())
    }
    async fn payload(&mut self, tag: &str, data: &[u8]) -> Result<()> {
        self.send(tag, &encode(data)?).await
    }
    async fn recv(&mut self, tag: &str, limit: usize) -> Result<Vec<u8>> {
        decode(&self.read(tag).await?, limit)
    }
    async fn number(&mut self, tag: &str, n: u64) -> Result<()> {
        let value = n.to_string();
        self.send(tag, &value).await?;
        ensure!(self.read("SUCC").await? == value, "Incorrect receipt");
        Ok(())
    }
    async fn handshake(&mut self, direction: Direction) -> Result<usize> {
        let line = self.line(4096).await?;
        let (_, peer) = line
            .split_once("::TRZSZ:TRANSFER:")
            .ok_or_else(|| anyhow::anyhow!("Missing transfer marker"))?;
        let mut fields = peer.split(':');
        let mode = if direction == Direction::Upload {
            "R"
        } else {
            "S"
        };
        ensure!(fields.next() == Some(mode), "Wrong transfer direction");
        let _version = fields.next();
        self.windows = fields
            .next()
            .is_some_and(|id| id.len() == 13 && id.ends_with("10"));
        // The extra listener advertised by some peers is never used.
        let mut action = serde_json::json!({"lang":"rust","version":env!("CARGO_PKG_VERSION"),"confirm":true,"binary":false,"support_dir":false,"protocol":1});
        if self.windows {
            action["newline"] = "!\n".into();
        }
        self.payload("ACT", &serde_json::to_vec(&action)?).await?;
        let cfg: serde_json::Value = serde_json::from_slice(&self.recv("CFG", 8192).await?)?;
        ensure!(
            cfg.is_object()
                && ["binary", "directory", "overwrite"]
                    .iter()
                    .all(|k| cfg.get(k).is_none_or(|v| v == false))
                && cfg
                    .get("protocol")
                    .is_none_or(|v| v.as_u64().is_some_and(|p| p <= 1)),
            "Unsupported mode"
        );
        let size = cfg
            .get("bufsize")
            .and_then(|v| v.as_u64())
            .unwrap_or(BLOCK as u64);
        ensure!(size >= 1024, "Invalid buffer size");
        Ok(size.min(BLOCK as u64) as usize)
    }
}

pub(super) async fn upload(
    wire: &mut (impl AsyncBufRead + AsyncWrite + Unpin),
    name: &str,
    file: &mut (impl AsyncRead + Unpin),
    size: u64,
    progress: &Progress,
) -> Result<()> {
    let mut link = Link {
        stream: wire,
        windows: false,
    };
    let n = link.handshake(Direction::Upload).await?;
    link.number("NUM", 1).await?;
    link.payload("NAME", name.as_bytes()).await?;
    ensure!(
        link.recv("SUCC", 255).await? == name.as_bytes(),
        "Remote name changed"
    );
    link.number("SIZE", size).await?;
    let mut block = vec![0; n];
    let mut done = 0;
    let mut checksum = md5::Context::new();
    while done < size {
        let n = n.min((size - done) as usize);
        file.read_exact(&mut block[..n]).await?;
        checksum.consume(&block[..n]);
        link.payload("DATA", &block[..n]).await?;
        ensure!(
            link.read("SUCC").await? == n.to_string(),
            "Wrong byte count"
        );
        done += n as u64;
        progress.update(done, size);
    }
    let digest = checksum.finalize();
    link.payload("MD5", &digest.0).await?;
    ensure!(
        link.recv("SUCC", 16).await? == digest.0,
        "Missing checksum receipt"
    );
    link.payload("EXIT", b"OK").await
}

pub(super) async fn download(
    wire: &mut (impl AsyncBufRead + AsyncWrite + Unpin),
    name: &str,
    file: &mut (impl AsyncWrite + Unpin),
    progress: &Progress,
) -> Result<()> {
    let mut link = Link {
        stream: wire,
        windows: false,
    };
    link.handshake(Direction::Download).await?;
    ensure!(link.read("NUM").await? == "1", "Expected one file");
    link.send("SUCC", "1").await?;
    ensure!(
        link.recv("NAME", 255).await? == name.as_bytes(),
        "Unexpected file"
    );
    link.payload("SUCC", name.as_bytes()).await?;
    let size = link.read("SIZE").await?.parse::<u64>()?;
    ensure!(size <= MAX_SIZE, "Oversized file");
    link.send("SUCC", &size.to_string()).await?;
    let mut done = 0;
    let mut checksum = md5::Context::new();
    while done < size {
        let data = link.recv("DATA", BLOCK.min((size - done) as usize)).await?;
        ensure!(!data.is_empty(), "Empty data");
        file.write_all(&data).await?;
        checksum.consume(&data);
        link.send("SUCC", &data.len().to_string()).await?;
        done += data.len() as u64;
        progress.update(done, size);
    }
    let digest = checksum.finalize();
    ensure!(
        link.recv("MD5", 16).await? == digest.0,
        "File checksum mismatch"
    );
    file.flush().await?;
    link.payload("SUCC", &digest.0).await?;
    link.payload("EXIT", b"OK").await
}

#[cfg(test)]
mod tests;
