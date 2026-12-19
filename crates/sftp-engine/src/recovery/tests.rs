use super::*;

#[tokio::test]
async fn active_records_are_exclusive_and_forget_keeps_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("file");
    fs::write(&file, b"local")?;
    let journal = Journal::new(dir.path().join("queue"), CancellationToken::new());
    let active = journal
        .begin(
            false,
            file.clone(),
            "/folder/data".into(),
            5,
            SystemTime::now(),
        )
        .await?;
    let part = dir.path().join(active.entry.part_name());
    fs::write(&part, b"loc")?;
    let item = active.entry.clone();
    assert!(journal.list().await?.is_empty());
    assert!(journal.acquire(&item).await.is_err());
    drop(active);
    assert_eq!(journal.list().await?, [item.clone()]);
    let other = Journal::new(dir.path().join("other"), CancellationToken::new());
    assert!(other.acquire(&item).await.is_err());
    let mut stale = item.clone();
    stale.remote = "/new".into();
    assert!(journal.acquire(&stale).await.is_err());
    stale.id = "../foo".into();
    assert!(journal.forget(&stale).await.is_err());
    journal.forget(&item).await?;
    assert_eq!(fs::read(&file)?, b"local");
    assert_eq!(fs::read(&part)?, b"loc");
    assert!(journal.list().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn unreadable_and_misnamed_records_never_authorize_copies() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let journal = Journal::new(dir.path().to_owned(), CancellationToken::new());
    let active = journal
        .begin(
            true,
            dir.path().join("test"),
            "/file".into(),
            10,
            SystemTime::now(),
        )
        .await?;
    let path = active.path.clone();
    drop(active);
    fs::rename(&path, dir.path().join("other.json"))?;
    fs::write(&path, b"incomplete")?;
    assert!(journal.list().await?.is_empty());
    Ok(())
}
