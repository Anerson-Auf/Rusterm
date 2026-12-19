use super::*;
use tokio::io::AsyncSeekExt;

const BLOCK: u64 = 64 * 1024;

#[derive(Clone, Copy)]
pub enum Position {
    Before(u64),
    After(u64),
    Tail,
    Follow(Checkpoint),
}

#[derive(Clone, Copy)]
pub struct Checkpoint {
    size: u64,
    suffix: [u8; 32],
}

impl Position {
    fn range(self, size: u64) -> Result<(u64, u64)> {
        let (start, end) = match self {
            Self::Before(end) => (end.saturating_sub(BLOCK), end),
            Self::After(start) => (start, start.saturating_add(BLOCK).min(size)),
            Self::Tail | Self::Follow(_) => (size.saturating_sub(BLOCK), size),
        };
        ensure!(start <= end && end <= size, tr::item_changed());
        Ok((start, end))
    }
}

pub struct Page {
    pub start: u64,
    pub end: u64,
    pub size: u64,
    pub text: String,
    pub rotated: bool,
    checkpoint: Option<Checkpoint>,
}

impl Page {
    pub fn follow(&self) -> Position {
        self.checkpoint
            .map(Position::Follow)
            .unwrap_or(Position::Tail)
    }
}

fn boundary(data: &[u8], index: usize) -> Result<usize> {
    if index == 0 {
        return Ok(0);
    }
    if data[index - 1] == b'\r' && data.get(index) == Some(&b'\n') {
        return Ok(index + 1);
    }
    let mut at = index;
    while data.get(at).is_some_and(|b| b & 0xc0 == 0x80) {
        at += 1;
        ensure!(at - index <= 3, tr::log_invalid());
    }
    Ok(at)
}

fn decode(data: &[u8], base: u64, start: u64, end: u64, size: u64) -> Result<Page> {
    let left = boundary(data, (start - base) as usize)?;
    let right = boundary(data, (end - base) as usize)?;
    let raw =
        std::str::from_utf8(&data[left..right]).map_err(|_| anyhow::anyhow!(tr::log_invalid()))?;
    let text = if base + left as u64 == 0 {
        raw.strip_prefix(BOM).unwrap_or(raw)
    } else {
        raw
    }
    .replace("\r\n", "\n");
    ensure!(!text.chars().any(unsafe_control), tr::log_invalid());
    let checkpoint = (base + right as u64 == size).then(|| {
        let mut suffix = [0; 32];
        let n = right.min(suffix.len());
        suffix[..n].copy_from_slice(&data[right - n..right]);
        Checkpoint { size, suffix }
    });
    Ok(Page {
        rotated: false,
        checkpoint,
        start: base + left as u64,
        end: base + right as u64,
        size,
        text,
    })
}

impl Files {
    /// Read one block, or return None for an unchanged follow checkpoint.
    pub async fn log_page(
        &self,
        directory: &str,
        name: &str,
        position: Position,
    ) -> Result<Option<Page>> {
        self.checked_folder(directory).await?;
        let path = join(directory, name)?;
        ensure!(!path.chars().any(unsafe_control), tr::invalid_remote_path());
        let regular = |attrs: FileAttributes| -> Result<u64> {
            ensure!(attrs.file_type().is_file(), tr::item_changed());
            attrs.size.context(tr::item_changed())
        };
        let named = regular(self.0.symlink_metadata(path.as_str()).await?)?;
        let mut file = self.0.open(path.as_str()).await?;
        let size = regular(file.metadata().await?)?;
        ensure!(size >= named, tr::item_changed());
        let mut rotated = false;
        if let Position::Follow(previous) = position {
            if size < previous.size {
                rotated = true;
            } else {
                let mut suffix = [0; 32];
                let n = previous.size.min(32) as usize;
                if n != 0 {
                    file.seek(std::io::SeekFrom::Start(previous.size - n as u64))
                        .await?;
                    file.read_exact(&mut suffix[..n]).await?;
                }
                rotated = suffix != previous.suffix;
                if !rotated && size == previous.size {
                    file.close().await?;
                    return Ok(None);
                }
            }
        }
        let (start, end) = position.range(size)?;
        // One preceding byte for CRLF and up to three continuation bytes for a UTF-8 scalar.
        let base = start.saturating_sub(1);
        let limit = end.saturating_add(3).min(size);
        file.seek(std::io::SeekFrom::Start(base)).await?;
        let mut data = vec![0; (limit - base) as usize];
        file.read_exact(&mut data).await?;
        ensure!(regular(file.metadata().await?)? >= size, tr::item_changed());
        file.close().await?;
        ensure!(
            regular(self.0.symlink_metadata(path.as_str()).await?)? >= size,
            tr::item_changed()
        );
        let mut page = decode(&data, base, start, end, size)?;
        page.rotated = rotated;
        Ok(Some(page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cuts_inside_utf8_and_crlf_preserve_every_character() -> Result<()> {
        let text = "a🚀ф\r\nb";
        let bytes = text.as_bytes();
        let size = bytes.len() as u64;
        for split in 1..size {
            let first = decode(bytes, 0, 0, split, size)?;
            let second = decode(&bytes[split as usize - 1..], split - 1, split, size, size)?;
            assert_eq!(first.end, second.start);
            assert_eq!(first.text + &second.text, "a🚀ф\nb");
        }
        assert!(decode(b"x\0", 0, 0, 2, 2).is_err());
        assert!(decode(b"x\xff", 0, 0, 2, 2).is_err());
        assert!(decode("x\u{202e}".as_bytes(), 0, 0, 4, 4).is_err());
        assert_eq!(
            Position::Tail.range(u64::MAX)?,
            (u64::MAX - BLOCK, u64::MAX)
        );
        assert!(Position::Before(200).range(20).is_err());
        Ok(())
    }
}
