use super::*;
use crate::{Size, input};

#[test]
fn rejects_paths_and_bad_speed_before_open() {
    let mut cfg = Config {
        device: if cfg!(windows) {
            "COM12"
        } else {
            "/dev/ttyUSB0"
        }
        .into(),
        baud: 115200,
        frame: 0,
        flow: 0,
    };
    assert!(cfg.valid());
    cfg.baud = 0;
    assert!(!cfg.valid());
    cfg.baud = 9600;
    for s in [
        "",
        "COM0",
        "COM-1",
        "COM1:",
        "COM2/file",
        "C:/temp/file",
        "NUL",
        "/dev/../file",
    ] {
        cfg.device = s.into();
        assert!(!cfg.valid());
    }
}

#[tokio::test]
async fn forwards_both_directions_and_releases_idle_port_on_close() -> Result<()> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let mut peer = TcpStream::connect(listener.local_addr()?).await?;
    let device = listener.accept().await?.0.into_std()?;
    device.set_nonblocking(false)?;
    device.set_read_timeout(Some(Duration::from_millis(50)))?;
    let cancel = CancellationToken::new();
    let (keys, rx) = input::channel(cancel.clone(), Size::default());
    let (tx, events) = async_channel::bounded(2);
    let task = tokio::spawn(pump(device.try_clone()?, device, rx, tx, cancel.clone()));
    tokio::time::timeout(Duration::from_secs(3), async {
        assert!(matches!(
            events.recv().await,
            Ok(Event::State(SessionState::Ready))
        ));
        keys.resize(Size::default());
        let bytes = (0..=255).cycle().take(525).collect::<Vec<u8>>();
        keys.write(bytes.clone()).unwrap();
        let mut actual = vec![0; bytes.len()];
        peer.read_exact(&mut actual).await.unwrap();
        assert_eq!(actual, bytes);
        peer.write_all(b"ok\r\n").await.unwrap();
        let mut response = vec![];
        while response.len() < 4 {
            let Event::Output(bytes) = events.recv().await.unwrap() else {
                panic!()
            };
            response.extend_from_slice(&bytes);
        }
        assert_eq!(response, b"ok\r\n");
        cancel.cancel();
        assert!(matches!(
            task.await.unwrap().unwrap(),
            DisconnectReason::User
        ));
        assert!(keys.write(vec![1]).is_err());
    })
    .await?;
    Ok(())
}
