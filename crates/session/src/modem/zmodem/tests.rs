use super::*;
use tokio::io::{AsyncWriteExt, BufReader, duplex};

fn progress() -> Progress {
    Progress::new(tokio::sync::watch::channel(super::super::Status::Starting).0)
}

#[tokio::test]
async fn binary_and_empty_files_round_trip_through_fragmented_streams() -> Result<()> {
    for n in [0, 1, 1024, 32771] {
        let bytes = (0..=255).cycle().take(n).collect::<Vec<u8>>();
        let mut input = bytes.as_slice();
        let mut output = vec![];
        let (a, b) = duplex(53);
        let mut sender = BufReader::new(a);
        let mut receiver = BufReader::new(b);
        frame::reply(&mut sender, ZRQINIT, 0).await?;
        let progress = progress();
        let both = async {
            tokio::try_join!(
                upload(&mut sender, "test.bin", &mut input, n as u64, &progress),
                download(&mut receiver, "test.bin", &mut output, &progress)
            )
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), both).await??;
        assert_eq!(output, bytes);
    }
    Ok(())
}

#[tokio::test]
async fn rejects_corruption_wrong_name_and_remote_commands() -> Result<()> {
    let mut packet = Vec::new();
    frame::append(&mut packet, b"test", END);
    packet[1] ^= 1;
    assert!(frame::packet(&mut packet.as_slice()).await.is_err());
    let mut header = frame::hex(ZFILE, 0);
    header[6] = b'f';
    assert!(frame::read(&mut header.as_slice()).await.is_err());
    for kind in [18, ZFILE] {
        let (mut client, mut fake) = duplex(1024);
        let mut msg = frame::header(kind, 0);
        frame::append(&mut msg, b"other\x001", WAIT);
        fake.write_all(&msg).await?;
        fake.shutdown().await?;
        let mut out = vec![];
        assert!(
            download(&mut client, "chosen", &mut out, &progress())
                .await
                .is_err()
        );
        assert!(out.is_empty());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires lrzsz on PATH and Python on Windows"]
async fn exchange_with_lrzsz() -> Result<()> {
    use std::{process::Stdio, time::Duration};
    use tokio::{process::Command, time::timeout};
    let temp = tempfile::tempdir()?;
    let data = (0..=255).cycle().take(70003).collect::<Vec<u8>>();
    for op in ["rz", "sz"] {
        #[cfg(not(windows))]
        let mut cmd = Command::new(op);
        // MSYS sz stalls after one block on Tokio's Windows pipes. Give it anonymous pipes.
        #[cfg(windows)]
        let mut cmd = {
            let mut run = Command::new("python");
            run.args(["-I", "-B", "-c", include_str!("peer.py"), op]);
            run
        };
        cmd.current_dir(temp.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd.args(["-q", "-b"]);
        if op == "rz" {
            cmd.arg("-p");
        } else {
            cmd.arg("./sample.bin");
        }
        let mut child = cmd.spawn()?;
        let mut stream = BufReader::new(tokio::io::join(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
        ));
        let mut out = vec![];
        let progress = progress();
        timeout(Duration::from_secs(10), async {
            if op == "rz" {
                upload(
                    &mut stream,
                    "sample.bin",
                    &mut data.as_slice(),
                    data.len() as u64,
                    &progress,
                )
                .await
            } else {
                download(&mut stream, "sample.bin", &mut out, &progress).await
            }
        })
        .await??;
        drop(stream);
        let result = timeout(Duration::from_secs(5), child.wait_with_output()).await??;
        ensure!(result.status.success(), "{} failed", op);
        if op == "rz" {
            assert_eq!(std::fs::read(temp.path().join("sample.bin"))?, data);
        } else {
            assert_eq!(out, data);
        }
    }
    Ok(())
}
