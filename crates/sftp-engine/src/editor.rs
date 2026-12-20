use super::*;
use std::sync::Arc;

pub mod log;

pub const LIMIT: usize = 256 * 1024;
const BOM: &str = "\u{feff}";

pub enum Edit {
    Open(Entry),
    Reload(Arc<Document>),
    Save {
        original: Arc<Document>,
        text: String,
        copy: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<u32>,
    uid: Option<u32>,
    gid: Option<u32>,
    mode: u32,
}

impl Stamp {
    fn read(attrs: FileAttributes) -> Result<Self> {
        ensure!(
            attrs.file_type().is_file() && attrs.size.is_some_and(|s| s <= LIMIT as u64),
            tr::text_file_only()
        );
        Ok(Self {
            size: attrs.len(),
            modified: attrs.mtime,
            uid: attrs.uid,
            gid: attrs.gid,
            mode: attrs.permissions.context(tr::text_file_only())? & 0o7777,
        })
    }
    fn can_replace(self) -> bool {
        self.mode & 0o7000 == 0
            && self.mode & 0o200 != 0
            && self.uid.is_some()
            && self.gid.is_some()
    }
}

#[derive(PartialEq, Eq)]
pub struct Document {
    directory: String,
    name: String,
    stamp: Stamp,
    text: String,
    bom: bool,
    crlf: bool,
}

fn unsafe_control(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(
            c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

fn validate(text: &str) -> Result<()> {
    ensure!(
        text.len() <= LIMIT && !text.chars().any(unsafe_control),
        tr::text_file_only()
    );
    Ok(())
}

fn decode_text(bytes: Vec<u8>) -> Result<(String, bool, bool)> {
    let raw = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!(tr::text_file_only()))?;
    let bom = raw.starts_with(BOM);
    let source = raw.strip_prefix(BOM).unwrap_or(&raw);
    let crlf = source.contains("\r\n");
    ensure!(
        !crlf || !source.replace("\r\n", "").contains('\n'),
        tr::text_newlines()
    );
    let text = source.replace("\r\n", "\n");
    validate(&text)?;
    Ok((text, bom, crlf))
}

pub fn read_local_text(directory: &Path, entry: &Entry) -> Result<String> {
    use std::io::Read;
    ensure!(
        !entry.directory && entry.size <= LIMIT as u64,
        tr::text_file_only()
    );
    local_name(&entry.name)?;
    let stamp = entry.stamp.context(tr::item_changed())?;
    let source = UploadSource::from_scan(directory.join(&entry.name), entry.size, stamp);
    let (mut file, _) = source.open()?;
    let mut bytes = Vec::with_capacity(entry.size as usize);
    (&mut file).take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    ensure!(
        bytes.len() as u64 == entry.size && after.len() == entry.size && after.modified()? == stamp,
        tr::item_changed()
    );
    Ok(decode_text(bytes)?.0)
}

impl Document {
    fn decode(directory: &str, name: &str, stamp: Stamp, bytes: Vec<u8>) -> Result<Self> {
        let (text, bom, crlf) = decode_text(bytes)?;
        Ok(Self {
            directory: directory.to_owned(),
            name: name.to_owned(),
            stamp,
            text,
            bom,
            crlf,
        })
    }

    fn encode(&self, text: &str) -> Result<Vec<u8>> {
        validate(text)?;
        let mut bytes = String::new();
        if self.bom {
            bytes.push_str(BOM);
        }
        if self.crlf {
            bytes.push_str(&text.replace('\n', "\r\n"));
        } else {
            bytes.push_str(text);
        }
        ensure!(bytes.len() <= LIMIT, tr::text_file_only());
        Ok(bytes.into_bytes())
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn line_ending(&self) -> &'static str {
        if self.crlf { "CRLF" } else { "LF" }
    }
}

impl Files {
    async fn read_text(&self, directory: &str, name: &str) -> Result<Document> {
        self.checked_folder(directory).await?;
        let path = join(directory, name)?;
        ensure!(!path.chars().any(unsafe_control), tr::invalid_remote_path());
        let stamp = Stamp::read(self.0.symlink_metadata(path.as_str()).await?)?;
        let mut file = self.0.open(path.as_str()).await?;
        ensure!(
            stamp == Stamp::read(file.metadata().await?)?,
            tr::text_conflict()
        );
        let mut data = Vec::with_capacity(stamp.size as usize);
        (&mut file)
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut data)
            .await?;
        ensure!(
            data.len() as u64 == stamp.size && stamp == Stamp::read(file.metadata().await?)?,
            tr::text_conflict()
        );
        file.close().await?;
        ensure!(
            stamp == Stamp::read(self.0.symlink_metadata(path.as_str()).await?)?,
            tr::text_conflict()
        );
        Document::decode(directory, name, stamp, data)
    }

    pub async fn edit_text(
        &self,
        directory: &str,
        edit: Edit,
        cancel: &CancellationToken,
    ) -> Result<Document> {
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        let (original, text, copy) = match edit {
            Edit::Open(entry) => {
                self.checked_folder(directory).await?;
                self.check_item(&join(directory, &entry.name)?, &entry)
                    .await?;
                ensure!(!entry.directory, tr::text_file_only());
                return self.read_text(directory, &entry.name).await;
            }
            Edit::Reload(original) => {
                ensure!(original.directory == directory, tr::folder_changed());
                return self.read_text(directory, &original.name).await;
            }
            Edit::Save {
                original,
                text,
                copy,
            } => (original, text, copy),
        };
        ensure!(original.directory == directory, tr::folder_changed());
        let name = copy.as_deref().unwrap_or(&original.name);
        let target = join(directory, name)?;
        ensure!(
            !target.chars().any(unsafe_control),
            tr::invalid_remote_path()
        );
        let data = original.encode(&text)?;
        let check = || async {
            if copy.is_some() {
                self.checked_folder(directory).await?;
                self.require_free_name(&target).await
            } else {
                ensure!(original.stamp.can_replace(), tr::text_permissions());
                ensure!(
                    self.read_text(directory, name).await? == *original,
                    tr::text_conflict()
                );
                Ok(())
            }
        };
        check().await?;
        let temp_name = format!(".rusterm-{}.part", uuid::Uuid::new_v4());
        let temp = join(directory, &temp_name)?;
        let attrs = FileAttributes {
            permissions: Some(0o600),
            ..Default::default()
        };
        let mut file = self
            .0
            .open_with_flags_and_attributes(
                temp.as_str(),
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                attrs,
            )
            .await?;
        let result = async {
            let created = Stamp::read(file.metadata().await?)?;
            ensure!(
                created.size == 0 && created.mode == 0o600,
                tr::text_permissions()
            );
            let mode = if copy.is_some() {
                0o600
            } else {
                ensure!(
                    created.uid == original.stamp.uid && created.gid == original.stamp.gid,
                    tr::text_permissions()
                );
                original.stamp.mode
            };
            file.write_all(&data).await?;
            file.flush().await?;
            if mode != created.mode {
                file.set_metadata(FileAttributes {
                    permissions: Some(mode),
                    ..Default::default()
                })
                .await?;
            }
            file.sync_all().await?;
            file.shutdown().await?;
            let mut staged = self.read_text(directory, &temp_name).await?;
            ensure!(
                staged.stamp.mode == mode
                    && staged.stamp.uid == created.uid
                    && staged.stamp.gid == created.gid
                    && staged.encode(&staged.text)? == data,
                tr::text_permissions()
            );
            // Do the content comparison last. Metadata alone misses same-second edits.
            check().await?;
            ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
            if copy.is_some() {
                self.0.rename(temp.as_str(), target.as_str()).await?;
            } else {
                ensure!(
                    self.0.posix_rename(temp.as_str(), target.as_str()).await?,
                    tr::text_save_copy()
                );
            }
            staged.name = name.to_owned();
            Ok(staged)
        }
        .await;
        drop(file);
        if result.is_err() {
            let _ = self.0.remove_file(temp).await;
        }
        result
    }
}

#[cfg(test)]
mod tests;
