use anyhow::{Result, ensure};
use std::io::Write;
use std::path::Path;
use zeroize::Zeroizing;

const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub struct Recording {
    data: Zeroizing<Vec<u8>>,
}

impl Recording {
    pub fn bytes(&self) -> usize {
        self.data.len()
    }

    pub fn append(&mut self, data: &[u8]) -> bool {
        let n = data.len().min(MAX_BYTES - self.data.len());
        self.data.extend_from_slice(&data[..n]);
        self.data.len() < MAX_BYTES
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("txt")),
            "Expected a text file"
        );
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        let output = Zeroizing::new(plain(&self.data));
        file.write_all(output.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

fn plain(data: &[u8]) -> String {
    enum State {
        Text,
        Esc,
        Csi,
        String,
        End,
    }
    let mut state = State::Text;
    let mut out = String::new();
    let mut cr = false;
    for c in String::from_utf8_lossy(data).chars() {
        state = match state {
            State::Text if c == '\x1b' => State::Esc,
            State::Text if c == '\u{009b}' => State::Csi,
            State::Text if matches!(c, '\u{0090}' | '\u{009d}'..='\u{009f}') => State::String,
            State::Text => {
                match c {
                    '\r' => out.push('\n'),
                    '\n' if cr => {}
                    '\n' | '\t' => out.push(c),
                    c if c.is_control()
                        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') => {}
                    _ => out.push(c),
                }
                cr = c == '\r';
                State::Text
            }
            State::Esc => match c {
                '[' => State::Csi,
                ']' | 'P' | 'X' | '^' | '_' => State::String,
                _ => State::Text,
            },
            State::Csi if ('@'..='~').contains(&c) => State::Text,
            State::Csi => State::Csi,
            State::String | State::End if c == '\x07' || c == '\u{009c}' => State::Text,
            State::String | State::End if c == '\x1b' => State::End,
            State::End if c == '\\' => State::Text,
            State::String | State::End => State::String,
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_text_export_filters_sequences_and_never_replaces_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("session.txt");
        let mut rec = Recording::default();
        for part in [
            "\x1b[31mred\x1b[0m\r\n\x1b]52;",
            "c;omit\x07текст\x1bPignore\x1b\\",
        ] {
            assert!(rec.append(part.as_bytes()));
        }
        rec.export(&path)?;
        assert_eq!(std::fs::read_to_string(&path)?, "red\nтекст");
        assert!(!rec.append(&vec![1; MAX_BYTES]));
        assert!(!rec.append(b"extra"));
        assert_eq!(rec.bytes(), MAX_BYTES);
        assert!(rec.export(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path)?, "red\nтекст");
        assert!(rec.export(&path.with_extension("cmd")).is_err());
        Ok(())
    }
}
