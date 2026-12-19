use super::*;
use tokio::io::{BufReader, duplex};

fn progress() -> Progress {
    Progress::new(tokio::sync::watch::channel(super::super::Status::Starting).0)
}

#[test]
fn rejects_overlong_decoded_frames_and_trailing_bytes() -> Result<()> {
    let value = encode(&vec![0; BLOCK + 1])?;
    assert!(decode(&value, BLOCK).is_err());
    let mut invalid = STANDARD.decode(encode(b"valid")?)?;
    invalid.push(1);
    assert!(decode(&STANDARD.encode(invalid), 16).is_err());
    Ok(())
}

#[tokio::test]
async fn requires_one_file_and_a_verified_checksum() -> Result<()> {
    for mode in ["ok", "corrupt", "many", "renamed"] {
        let (client, server) = duplex(8192);
        let mut wire = BufReader::new(client);
        let mut out = vec![];
        let progress = progress();
        let server = async {
            let mut s = BufReader::new(server);
            let mut link = Link {
                stream: &mut s,
                windows: false,
            };
            link.stream
                .write_all(b"\x1b7::TRZSZ:TRANSFER:S:1.1.8:1234567890100:0\r\n")
                .await?;
            link.recv("ACT", 2048).await?;
            link.payload("CFG", br#"{"protocol":1}"#).await?;
            if mode == "many" {
                link.send("NUM", "2").await?;
                return Ok::<(), anyhow::Error>(());
            }
            link.number("NUM", 1).await?;
            link.payload("NAME", if mode == "renamed" { b"other" } else { b"a" })
                .await?;
            if mode == "renamed" {
                return Ok(());
            }
            assert_eq!(link.recv("SUCC", 16).await?, b"a");
            link.number("SIZE", 3).await?;
            link.payload("DATA", b"xyz").await?;
            assert_eq!(link.read("SUCC").await?, "3");
            let sum = md5::compute(if mode == "corrupt" { b"bad" } else { b"xyz" });
            link.payload("MD5", &sum.0).await?;
            if mode == "ok" {
                assert_eq!(link.recv("SUCC", 16).await?, sum.0);
                assert_eq!(link.recv("EXIT", 32).await?, b"OK");
            }
            Ok(())
        };
        let (a, b) = tokio::join!(server, download(&mut wire, "a", &mut out, &progress));
        a?;
        assert_eq!(b.is_ok(), mode == "ok");
        if mode == "ok" {
            assert_eq!(out, b"xyz");
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires Python 3 and the trzsz-svr package"]
async fn exchange_with_trzsz() -> Result<()> {
    use std::{process::Stdio, time::Duration};
    use tokio::{process::Command, time::timeout};
    let temp = tempfile::tempdir()?;
    let data = (0..=255).cycle().take(180019).collect::<Vec<u8>>();
    for op in ["recv", "send"] {
        let mut cmd = Command::new(if cfg!(windows) { "python" } else { "python3" });
        cmd.current_dir(temp.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd.args(["-B", "-m", &format!("trzsz.svr.{op}"), "-q", "-B", "64K"]);
        if op == "send" {
            cmd.arg("./sample.bin");
        }
        let mut child = cmd.spawn()?;
        let mut stream = BufReader::new(tokio::io::join(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
        ));
        let mut out = vec![];
        let progress = progress();
        timeout(Duration::from_secs(12), async {
            if op == "recv" {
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
        let mut tail = vec![];
        timeout(
            Duration::from_secs(5),
            (&mut stream).take(8192).read_to_end(&mut tail),
        )
        .await??;
        drop(stream);
        let result = timeout(Duration::from_secs(5), child.wait_with_output()).await??;
        ensure!(result.status.success(), "{} failed", op);
        if op == "recv" {
            assert_eq!(std::fs::read(temp.path().join("sample.bin"))?, data);
        } else {
            assert_eq!(out, data);
        }
    }
    Ok(())
}
