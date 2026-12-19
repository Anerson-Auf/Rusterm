use super::super::{Profile, Profiles};
use anyhow::Result;
use std::time::Instant;

fn median(mut samples: Vec<u128>) -> u128 {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

#[test]
#[ignore = "times opening SQLite, revisiting a verified account and sharing profiles"]
fn measure_profiles() -> Result<()> {
    for count in [0, 5000, 20000] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = Profiles::open_with_store(root, None)?.writer.unwrap().db;
        db.execute_batch(&format!(
            "BEGIN;
             WITH RECURSIVE n(i) AS (SELECT 1 WHERE {count} > 0 UNION ALL SELECT i+1 FROM n WHERE i<{count})
             INSERT INTO known_hosts SELECT printf('[db%d]:22',i),printf('test-pin-%d',i) FROM n;
             INSERT INTO verified_accounts SELECT endpoint,'operator' FROM known_hosts;
             COMMIT;"
        ))?;
        drop(db);
        let mut opening = vec![];
        for _ in 0..7 {
            let start = Instant::now();
            let profiles = Profiles::open_with_store(root, None)?;
            opening.push(start.elapsed().as_micros());
            assert_eq!(profiles.known.len(), count);
            assert_eq!(profiles.accounts.len(), count);
        }
        let profile = Profile {
            host: "work".into(),
            port: 22,
            user: "deploy".into(),
            key: None,
        };
        let mut writer = Profiles::open_with_store(root, None)?.writer.unwrap();
        writer.trust(&profile, "work-key")?;
        let mut current = writer.remember_login(&profile, "work-key", None)?;
        let mut login = vec![];
        let mut share = vec![];
        for _ in 0..15 {
            let start = Instant::now();
            let next = writer.remember_login(&profile, "work-key", None)?;
            login.push(start.elapsed().as_micros());
            let start = Instant::now();
            let other = std::hint::black_box(current.snapshot());
            share.push(start.elapsed().as_nanos());
            assert_eq!(other.equipment_pin(&profile).as_deref(), Some("work-key"));
            assert_eq!(other.known.len(), count + 1);
            assert_eq!(other.accounts.len(), count + 1);
            current = next;
        }
        println!(
            "profiles_sample rows={count} open_us={} visit_us={} share_ns={}",
            median(opening),
            median(login),
            median(share)
        );
    }
    Ok(())
}
