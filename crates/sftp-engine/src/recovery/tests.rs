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
async fn waiting_files_survive_disconnect_but_not_removal_or_completion() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let journal = Journal::new(dir.path().join("queue"), CancellationToken::new());
    let mut files = vec![];
    for name in ["file1", "file2", "file3", "file4"] {
        let local = dir.path().join(name);
        fs::write(&local, name)?;
        files.push(QueuedFile {
            upload: true,
            local,
            remote: format!("/log/{name}"),
            source: None,
        });
    }
    let waiting = Waiting::new(files.clone());
    waiting.advance(&journal, "/log/file1".into()).await?;
    waiting.remove("/log/file3".into()).await?;
    assert!(journal.list().await?.is_empty());
    drop(waiting);
    let list = journal.list().await?;
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|i| i.waiting() && i.total == 5));
    assert!(list.iter().any(|i| i.remote == "/log/file2"));
    assert!(list.iter().any(|i| i.remote == "/log/file4"));
    let other = Journal::new(dir.path().join("other"), CancellationToken::new());
    assert!(other.acquire(&list[0]).await.is_err());
    let mut stale = list[0].clone();
    stale.total += 1;
    assert!(journal.acquire(&stale).await.is_err());
    let lock = journal.acquire(&list[0]).await?;
    assert!(journal.acquire(&list[1]).await.is_err());
    lock.finish().await?;
    assert!(journal.acquire(&list[0]).await.is_err());
    journal.forget(&list[1]).await?;
    let waiting = Waiting::new(files);
    waiting.advance(&journal, "/log/file1".into()).await?;
    waiting.discard().await?;
    assert_eq!(fs::read_dir(&journal.root)?.count(), 0);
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
    let path = journal.root.join(format!("{}.json", active.entry.id()));
    drop(active);
    fs::rename(&path, dir.path().join("other.json"))?;
    fs::write(&path, b"incomplete")?;
    assert!(journal.list().await?.is_empty());
    Ok(())
}
