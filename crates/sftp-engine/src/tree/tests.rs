use super::*;

fn entry(name: &str) -> Entry {
    Entry {
        name: name.into(),
        directory: true,
        size: 0,
        stamp: None,
        hidden: false,
    }
}

fn upload(path: &Path) -> Result<FolderPlan> {
    FolderPlan::new(
        FolderCopy {
            direction: Direction::Upload,
            local: path.into(),
            item: entry("source"),
        },
        "/srv",
    )
}

#[test]
fn rejects_bad_components_and_bounds_the_scan() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut plan = upload(dir.path())?;
    for name in ["..", "C:", "dir/file", "NUL.txt", r"dir\file"] {
        assert!(plan.append(0, entry(name)).is_err());
    }
    for i in 0..64 {
        plan.append(i, entry("child"))?;
    }
    assert!(plan.append(64, entry("overflow")).is_err());
    plan.omitted = 100_000;
    assert!(plan.check_limits().is_err());
    plan.omitted = 0;
    plan.names = 16 * 1024 * 1024;
    assert!(plan.append(0, entry("beyond")).is_err());
    Ok(())
}

#[tokio::test]
async fn cancelled_scans_and_changed_sources_cannot_start_a_copy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir(&root)?;
    let path = root.join("settings");
    fs::write(&path, b"before")?;
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(upload(dir.path())?.scan_local(&cancel).is_err());
    let plan = upload(dir.path())?.scan_local(&CancellationToken::new())?;
    let (_, item) = &plan.files[0];
    fs::write(&path, b"modified")?;
    let source = UploadSource::from_scan(path, item.size, item.stamp.unwrap());
    assert!(source.open_file().await.is_err());
    Ok(())
}
