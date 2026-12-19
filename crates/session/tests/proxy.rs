use russh::{
    keys::{Algorithm, HashAlg, PrivateKey},
    server,
};
use rusterm_ssh_engine::{AuthMethod, Config, KeepAliveConfig, SshError, SshSession};
use std::{process::Command, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

struct Endpoint;

impl server::Handler for Endpoint {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, _: &str) -> Result<server::Auth, Self::Error> {
        assert_eq!(user, "operator");
        Ok(server::Auth::Accept)
    }
}

#[tokio::test]
async fn proxy_transport() -> anyhow::Result<()> {
    // Each child has its own process-wide proxy setting.
    if let Ok(pin) = std::env::var("RUSTERM_TEST_PROXY_PIN") {
        let cfg = Config {
            fingerprint: Some(pin),
            host: "service.invalid".into(),
            port: 2222,
            username: "operator".into(),
            connect_timeout: Duration::from_secs(5),
            auth_timeout: Duration::from_secs(5),
            auth: AuthMethod::WithPassword {
                password: String::new(),
            },
            keep_alive_cfg: KeepAliveConfig {
                interval: Duration::from_secs(30),
                max_attempts: 2,
            },
        };
        let login = SshSession::connect(cfg).await;
        match std::env::var("RUSTERM_TEST_PROXY_CASE")?.as_str() {
            "deny" => assert!(matches!(login, Err(SshError::ProxyFailed))),
            "changed" => assert!(matches!(login, Err(SshError::HostKeyChanged { .. }))),
            _ => assert!(login?.is_connected()),
        }
        return Ok(());
    }

    for (scheme, case) in [
        ("http", "accept"),
        ("socks5", "accept"),
        ("http", "deny"),
        ("socks5", "changed"),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("{scheme}://{}", listener.local_addr()?);
        let host = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
        let pin = if case == "changed" {
            "wrong".into()
        } else {
            host.public_key().fingerprint(HashAlg::Sha256).to_string()
        };
        let exe = std::env::current_exe()?;
        let process = tokio::task::spawn_blocking(move || {
            Command::new(exe)
                .args(["--exact", "proxy_transport"])
                .env("RUSTERM_SSH_PROXY", url)
                .env("RUSTERM_TEST_PROXY_CASE", case)
                .env("RUSTERM_TEST_PROXY_PIN", pin)
                .output()
        });
        let proxy = async {
            let (mut socket, _) = listener.accept().await?;
            if scheme == "http" {
                let request =
                    b"CONNECT service.invalid:2222 HTTP/1.1\r\nHost: service.invalid:2222\r\n\r\n";
                let mut bytes = vec![0; request.len()];
                socket.read_exact(&mut bytes).await?;
                assert_eq!(&bytes, request);
                if case == "deny" {
                    socket
                        .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                        .await?;
                    return Ok::<(), anyhow::Error>(());
                }
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nX-Test: 1\r\n\r\n")
                    .await?;
            } else {
                let mut greeting = [0; 3];
                socket.read_exact(&mut greeting).await?;
                assert_eq!(greeting, [5, 1, 0]);
                socket.write_all(&[5, 0]).await?;
                let mut request = [0; 22];
                socket.read_exact(&mut request).await?;
                assert_eq!(&request[..5], &[5, 1, 0, 3, 15]);
                assert_eq!(&request[5..20], b"service.invalid");
                assert_eq!(&request[20..], &2222u16.to_be_bytes());
                socket.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 22]).await?;
            }
            let config = Arc::new(server::Config {
                keys: vec![host],
                ..Default::default()
            });
            if let Ok(connection) = server::run_stream(config, socket, Endpoint).await {
                let _ = connection.await;
            }
            Ok(())
        };
        tokio::time::timeout(Duration::from_secs(12), proxy).await??;
        let out = process.await??;
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}
