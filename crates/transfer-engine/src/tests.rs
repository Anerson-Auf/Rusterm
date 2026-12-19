use super::*;
use std::cell::Cell;

#[tokio::test]
async fn relay_shares_the_global_slot_and_reserves_both_hosts_once() {
    let transfers = TransferManager::default();
    let live = CancellationToken::new();
    let first = transfers
        .acquire_for("B", Some("A"), &live, || panic!())
        .await
        .unwrap();
    let second = transfers
        .acquire_for("A", Some("B"), &live, || panic!())
        .await
        .unwrap();
    assert_eq!(transfers.capacity.available_permits(), 2);
    for key in ["A", "B"] {
        let cancel = CancellationToken::new();
        assert!(
            transfers
                .acquire(key, &cancel, || cancel.cancel())
                .await
                .is_none()
        );
    }
    drop(first);
    let same = transfers
        .acquire_for("A", Some("A"), &live, || panic!())
        .await
        .unwrap();
    let on_b = transfers.acquire("B", &live, || panic!()).await.unwrap();
    drop((second, same, on_b));
    assert_eq!(transfers.capacity.available_permits(), 4);
}

#[tokio::test]
async fn host_backlog_does_not_consume_the_remaining_global_slots() {
    let transfers = TransferManager::default();
    let live = CancellationToken::new();
    let waiting = Cell::new(0);
    let queued = || waiting.set(waiting.get() + 1);
    let a = transfers.acquire("A", &live, queued).await.unwrap();
    let b = transfers.acquire("A", &live, queued).await.unwrap();
    let blocked = transfers.acquire("A", &live, queued);
    tokio::pin!(blocked);
    tokio::select! { biased; _=&mut blocked=>panic!("third host transfer started"), _=std::future::ready(())=>{} }
    let c = transfers.acquire("B", &live, queued).await.unwrap();
    let d = transfers.acquire("C", &live, queued).await.unwrap();
    assert_eq!(waiting.get(), 1);
    let cancel = CancellationToken::new();
    let fifth = transfers.acquire("D", &cancel, queued);
    tokio::pin!(fifth);
    tokio::select! { biased; _=&mut fifth=>panic!("fifth global transfer started"), _=std::future::ready(())=>{} }
    assert_eq!(waiting.get(), 2);
    cancel.cancel();
    assert!(fifth.await.is_none());
    drop(a);
    let next = blocked.await.unwrap();
    assert_eq!(transfers.capacity.available_permits(), 0);
    drop((next, b, c, d));
    assert_eq!(transfers.capacity.available_permits(), 4);
    assert!(transfers.acquire("E", &cancel, queued).await.is_none());
    assert_eq!(transfers.servers.lock().unwrap().len(), 1);
}

#[test]
fn estimates_exclude_wait_and_follow_recent_throughput() {
    let mut m = Meter::default();
    let start = Instant::now();
    assert!(Progress::Waiting.eta().is_none());
    assert!(m.sample(start, 0, 1101).eta().is_none());
    assert!(
        m.sample(start + Duration::from_millis(100), 100, 1101)
            .eta()
            .is_none()
    );
    let p = m.sample(start + Duration::from_secs(1), 1000, 1101);
    assert_eq!(
        p,
        Progress::Running {
            done: 1000,
            total: 1101,
            bytes_per_second: Some(1000)
        }
    );
    assert_eq!(p.eta(), Some(Duration::from_secs(1)));
    for t in 2..=6 {
        m.sample(start + Duration::from_secs(t), 1000 + 10 * (t - 1), 1101);
    }
    let slower = m.sample(start + Duration::from_secs(7), 1060, 1101);
    assert_eq!(slower.eta(), Some(Duration::from_secs(5)));
    assert!(
        m.sample(start + Duration::from_secs(8), 1101, 1101)
            .eta()
            .is_none()
    );
    assert!(
        m.sample(start + Duration::from_secs(10), 0, 0)
            .eta()
            .is_none()
    );
    assert!(
        m.sample(start + Duration::from_secs(11), 0, 100)
            .eta()
            .is_none()
    );
    for i in 1..=1000 {
        m.sample(
            start + Duration::from_secs(11) + Duration::from_millis(i),
            i,
            u64::MAX,
        );
    }
    assert!(m.samples.len() <= 64);
}
