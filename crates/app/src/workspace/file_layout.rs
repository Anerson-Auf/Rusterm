use std::{cell::Cell, io::Read, path::Path, rc::Rc};

#[derive(Clone, Copy, PartialEq, Debug)]
struct Values {
    split: f32,
    collapsed: bool,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            split: 0.52,
            collapsed: false,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct FileLayout(Rc<Cell<Values>>);

impl FileLayout {
    pub fn load(path: &Path) -> Self {
        let read = || -> Option<Values> {
            let mut input = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(257)
                .read_to_end(&mut input)
                .ok()?;
            if input.len() > 256 {
                return None;
            }
            let json: serde_json::Value = serde_json::from_slice(&input).ok()?;
            let split = json.get("split")?.as_f64()? as f32;
            let collapsed = json.get("collapsed")?.as_bool()?;
            (0.05..=0.95)
                .contains(&split)
                .then_some(Values { split, collapsed })
        };
        Self(Rc::new(Cell::new(read().unwrap_or_default())))
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Missing layout directory"))?;
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        let Values { split, collapsed } = self.0.get();
        serde_json::to_writer(
            &mut file,
            &serde_json::json!({ "split":split, "collapsed":collapsed }),
        )?;
        file.persist(path)?;
        Ok(())
    }

    pub fn split(&self) -> f32 {
        self.0.get().split
    }

    pub fn set_split(&self, split: f32) {
        self.0.set(Values {
            split: split.clamp(0.05, 0.95),
            ..self.0.get()
        });
    }

    pub fn collapsed(&self) -> bool {
        self.0.get().collapsed
    }

    pub fn set_collapsed(&self, collapsed: bool) {
        self.0.set(Values {
            collapsed,
            ..self.0.get()
        });
    }
}

#[test]
fn restores_layout_and_rejects_bad_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layout.json");
    let prefs = FileLayout::load(&path);
    assert_eq!(prefs.0.get(), Values::default());
    prefs.set_split(0.63);
    prefs.set_collapsed(true);
    prefs.save(&path).unwrap();
    assert_eq!(FileLayout::load(&path).0.get(), prefs.0.get());
    prefs.set_collapsed(false);
    prefs.save(&path).unwrap();
    assert!(!FileLayout::load(&path).collapsed());
    for bytes in [
        br#"{"split":-2,"collapsed":true}"#.to_vec(),
        vec![b' '; 500],
        b"{".to_vec(),
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(FileLayout::load(&path).0.get(), Values::default());
    }
}
