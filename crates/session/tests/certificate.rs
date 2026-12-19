use russh::{
    keys::{
        Algorithm, Certificate, HashAlg, PrivateKey,
        ssh_key::{
            LineEnding,
            certificate::{Builder, CertType},
        },
    },
    server,
};
use rusterm_ssh_engine::{AuthMethod, Config, KeepAliveConfig, SshError, SshSession};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::net::TcpListener;

struct Authority {
    expected: Certificate,
    accepted: Arc<AtomicUsize>,
}

impl server::Handler for Authority {
    type Error = russh::Error;

    async fn auth_openssh_certificate(
        &mut self,
        user: &str,
        cert: &Certificate,
    ) -> Result<server::Auth, Self::Error> {
        assert_eq!(user, "operator");
        assert_eq!(self.expected.public_key(), cert.public_key());
        assert_eq!(self.expected.signature_key(), cert.signature_key());
        self.accepted.fetch_add(1, Ordering::Relaxed);
        Ok(server::Auth::Accept)
    }
}

fn key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()
}

#[tokio::test]
async fn user_certificate_login_never_falls_back_to_the_raw_key() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("id_ed25519");
    let certificate = dir.path().join("id_ed25519-cert.pub");
    let issuer = key();
    let user = key();
    user.write_openssh_file(&path, LineEnding::LF)?;
    let issued = |subject: &PrivateKey, kind: CertType, end: u64| {
        let mut builder =
            Builder::new_with_random_nonce(&mut rand::rng(), subject.public_key().clone(), 0, end)
                .unwrap();
        builder.cert_type(kind).unwrap();
        builder.valid_principal("operator").unwrap();
        builder.sign(&issuer).unwrap()
    };
    let expected = issued(&user, CertType::User, u64::MAX);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let host = key();
    let pin = host.public_key().fingerprint(HashAlg::Sha256).to_string();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let trusted = expected.clone();
    let server = tokio::spawn(async move {
        let config = Arc::new(server::Config {
            keys: vec![host],
            ..Default::default()
        });
        while let Ok((socket, _)) = listener.accept().await {
            let handler = Authority {
                expected: trusted.clone(),
                accepted: count.clone(),
            };
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    let config = || Config {
        fingerprint: Some(pin.clone()),
        host: "127.0.0.1".into(),
        port,
        username: "operator".into(),
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(5),
        auth: AuthMethod::Certificate {
            path: path.clone(),
            certificate: certificate.clone(),
            passphrase: None,
        },
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(30),
            max_attempts: 2,
        },
    };
    let mut wrong_host = config();
    wrong_host.fingerprint = Some("wrong".to_owned());
    assert!(matches!(
        SshSession::connect(wrong_host).await,
        Err(SshError::HostKeyChanged { .. })
    ));
    for invalid in [
        issued(&key(), CertType::User, u64::MAX),
        issued(&user, CertType::Host, u64::MAX),
        issued(&user, CertType::User, 2),
    ] {
        std::fs::write(&certificate, invalid.to_openssh()?)?;
        assert!(matches!(
            SshSession::connect(config()).await,
            Err(SshError::CertificateInvalid)
        ));
    }
    assert_eq!(accepted.load(Ordering::Relaxed), 0);
    std::fs::write(&certificate, expected.to_openssh()?)?;
    let session = SshSession::connect(config()).await?;
    assert!(session.is_connected());
    assert!(accepted.load(Ordering::Relaxed) > 0);
    server.abort();
    Ok(())
}
