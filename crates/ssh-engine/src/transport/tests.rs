use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn tcp_probes_follow_ssh_settings_and_eof_is_recorded() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    for interval in [None, Some(Duration::from_secs(20))] {
        let client = TcpStream::connect(listener.local_addr()?).await?;
        let (mut peer, _) = listener.accept().await?;
        let failure = FailureSlot::default();
        let mut transport = Transport::new(client, interval, failure.clone());
        assert!(transport.socket.nodelay()?);
        assert_eq!(
            SockRef::from(&transport.socket).keepalive()?,
            interval.is_some()
        );
        peer.write_all(b"ok").await?;
        peer.shutdown().await?;
        let mut empty = [];
        transport.read_exact(&mut empty).await?;
        let mut data = [0; 2];
        transport.read_exact(&mut data).await?;
        assert_eq!(&data, b"ok");
        assert!(failure.get().is_none());
        assert_eq!(transport.read(&mut data).await?, 0);
        assert_eq!(failure.get(), Some(&TransportFailure::Eof));
    }
    Ok(())
}

#[test]
fn disconnect_metadata_excludes_remote_text() {
    use russh::client::{DisconnectReason, RemoteDisconnectInfo};
    let peer = DisconnectReason::ReceivedDisconnect(RemoteDisconnectInfo {
        reason_code: russh::Disconnect::ByApplication,
        message: "private".into(),
        lang_tag: "private".into(),
    });
    assert_eq!(
        TransportFailure::from_ssh(peer),
        TransportFailure::PeerDisconnect(11)
    );
    let timeout = DisconnectReason::Error(russh::Error::KeepaliveTimeout);
    assert_eq!(
        TransportFailure::from_ssh(timeout),
        TransportFailure::KeepaliveTimeout
    );
    let reset = io::Error::new(ErrorKind::ConnectionReset, "private");
    assert_eq!(
        TransportFailure::socket(&reset),
        TransportFailure::Socket(ErrorKind::ConnectionReset, None)
    );
}
