use super::*;

const SAMPLE: &str = "cpu  10 5 5 80 10 0 0 0 6 1
MemTotal:        2048 kB
MemFree:          100 kB
MemAvailable:     512 kB
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 90000 1 0 0 0 0 0 0 90000 1 0 0 0 0 0 0
  eth0: 1000 2 0 0 0 0 0 0 3000 2 0 0 0 0 0 0
Filesystem     1024-blocks  Used Available Capacity Mounted on
/dev/mapper/volume name 1000 400 500 45% /
";

#[test]
fn first_sample_has_capacity_but_no_rates() {
    let a = Snapshot::parse(SAMPLE).unwrap();
    let stats = a.stats(None);
    assert_eq!(stats.cpu, None);
    assert_eq!(stats.network, None);
    assert_eq!(
        stats.memory,
        Usage {
            used: 1536 * 1024,
            total: 2048 * 1024
        }
    );
    assert_eq!(stats.memory.percent(), 75);
    assert_eq!(stats.root.percent(), 40);
    assert_eq!(a.total, 110);
    assert_eq!(a.idle, 90);
    assert_eq!(a.interfaces.len(), 1);
}

#[test]
fn rates_use_elapsed_time_and_ignore_resets() {
    let a = Snapshot::parse(SAMPLE).unwrap();
    let mut b = Snapshot::parse(
        &SAMPLE
            .replace("10 5 5 80", "15 5 5 95")
            .replace("eth0: 1000", "eth0: 1600")
            .replace(" 3000 2", " 3400 2")
            .replace("90000", "99000"),
    )
    .unwrap();
    b.time = a.time + Duration::from_secs(2);
    let stats = b.stats(Some(&a));
    assert_eq!(stats.cpu, Some(25));
    assert_eq!(stats.network, Some((300, 200)));
    b.total = 5;
    b.interfaces.get_mut("eth0").unwrap().0 = 1;
    let stats = b.stats(Some(&a));
    assert_eq!(stats.cpu, None);
    assert_eq!(stats.network, None);
}

#[test]
fn mount_names_and_per_interface_rates_survive_a_change_of_links() {
    let a = Snapshot::parse(SAMPLE).unwrap();
    let extra = "uptime 90061.50 10000.25\n/dev/sda 1000 500 450 53% /media/data drive\n/dev/sdb 1000 500 400 56% /bad\u{202e}name\n";
    let mut b = Snapshot::parse(&(SAMPLE.replace("eth0: 1000", "eth0: 2200") + extra)).unwrap();
    b.time = a.time + Duration::from_secs(3);
    b.interfaces.insert("vpn".into(), (500, 400));
    let stats = b.stats(Some(&a));
    assert_eq!(stats.uptime, Some(90061));
    assert_eq!(stats.network, None);
    assert_eq!(stats.details.len(), 3);
    assert_eq!(
        stats.details[0],
        Detail::Mount(
            "/media/data drive".into(),
            Usage {
                total: 1024000,
                used: 512000
            }
        )
    );
    assert_eq!(
        stats.details[1],
        Detail::Interface("eth0".into(), Some((400, 0)))
    );
    assert_eq!(stats.details[2], Detail::Interface("vpn".into(), None));
}

#[test]
fn process_samples_are_bounded_and_do_not_request_arguments() {
    assert!(!PROCESS_QUERY.contains("args"));
    assert!(PROCESS_QUERY.contains("comm="));
    let mut sample =
        format!("{SAMPLE}uptime 12.0 0.1\nprocesses\n5 NaN 56 invalid\n6 0.0 12 bad\u{202e}name\n");
    for i in 1..100 {
        sample.push_str(&format!("{i} 202.3 256 worker thread\n"));
    }
    let readings = Snapshot::parse(&sample).unwrap().stats(None);
    assert_eq!(readings.processes.len(), 25);
    assert_eq!(readings.processes[0].name, "worker thread");
    assert_eq!(readings.processes[0].rss, 256 * 1024);
    assert_eq!(readings.processes[0].cpu, "202.3");
}

#[test]
fn history_discards_old_samples_and_keeps_each_reading_immutable() {
    let mut stats = Snapshot::parse(SAMPLE).unwrap().stats(None);
    let mut history = History::default();
    history.append(&mut stats);
    let first = stats.history.clone();
    for n in 1..=60 {
        stats.cpu = Some(n);
        history.append(&mut stats);
    }
    assert_eq!(
        first.as_ref(),
        &[Load {
            cpu: None,
            memory: 75
        }]
    );
    assert_eq!(stats.history.len(), 30);
    assert_eq!(stats.history[0].cpu, Some(31));
    assert_eq!(stats.history.last().unwrap().cpu, Some(60));
}

#[test]
fn refuse_partial_or_overflowing_samples() {
    for s in [
        SAMPLE.replace("MemAvailable:", "MemFree:"),
        SAMPLE.replace("2048 kB", "0 kB"),
        SAMPLE.replace("2048 kB", "18446744073709551615 kB"),
        SAMPLE.replace(" 512 kB", " 4096 kB"),
        SAMPLE.replace("Inter-|", "broken"),
        SAMPLE.replace("45% /", "45% /mnt"),
        SAMPLE.replace("1000 400 500", "1000 1100 500"),
        SAMPLE.replace("cpu  10", "cpu  18446744073709551615"),
    ] {
        assert!(Snapshot::parse(&s).is_none());
    }
}
