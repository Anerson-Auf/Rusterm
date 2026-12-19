use super::{Layout, tr};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedWindow {
    pub bounds: [f32; 4],
    pub layout: Layout,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceFile {
    pub windows: Vec<SavedWindow>,
}

impl WorkspaceFile {
    fn check(&self) -> Result<()> {
        ensure!((1..=12).contains(&self.windows.len()), tr::bad_layout());
        let mut total = 0;
        for window in &self.windows {
            let [x, y, width, height] = window.bounds;
            ensure!(
                x.abs() <= 65536.
                    && y.abs() <= 65536.
                    && (1.0..=16384.).contains(&width)
                    && (1.0..=16384.).contains(&height),
                tr::bad_layout()
            );
            window.layout.check()?;
            total += window.layout.tabs.len();
        }
        ensure!(total <= 200, tr::bad_layout());
        Ok(())
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        self.check()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(bytes.len() <= LIMIT, tr::bad_layout());
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(path).map_err(|error| error.error)?;
        Ok(())
    }

    pub fn import(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), tr::bad_layout());
        let mut bytes = vec![];
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= LIMIT, tr::bad_layout());
        let value: Self = serde_json::from_slice(&bytes)?;
        value.check()?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Tab;

    #[test]
    fn named_layouts_do_not_overwrite_files_or_accept_commands() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("night.json");
        let window = || SavedWindow {
            bounds: [-1200., 0., 900., 650.],
            layout: Layout {
                tabs: vec![Tab::Local],
                active: Some(0),
                pinned: 1,
                groups: vec![],
            },
        };
        let saved = WorkspaceFile {
            windows: vec![window(), window()],
        };
        saved.export(&path)?;
        assert!(saved.export(&path).is_err());
        let mut restored = WorkspaceFile::import(&path)?;
        assert_eq!(restored.windows.len(), 2);
        let mut json = serde_json::to_value(&restored)?;
        json["windows"][0]["command"] = "run".into();
        std::fs::write(&path, serde_json::to_vec(&json)?)?;
        assert!(WorkspaceFile::import(&path).is_err());
        restored.windows[1].layout.active = Some(2);
        assert!(restored.check().is_err());
        assert!(
            WorkspaceFile {
                windows: (0..13).map(|_| window()).collect()
            }
            .check()
            .is_err()
        );
        Ok(())
    }
}
