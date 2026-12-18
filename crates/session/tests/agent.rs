use russh::{
    keys::{
        Algorithm, HashAlg, PrivateKey,
        agent::{client::AgentClient, server as agent},
    },
    server,
};
use rusterm_ssh_engine::{
    Agent, AuthMethod, Config, Disconnect, KeepAliveConfig, SshError, SshSession,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, duplex},
    net::TcpListener,
    time::timeout,
};

#[derive(Clone, Default)]
struct Server {
    offered: Arc<Mutex<Vec<String>>>,
    verified: Arc<Mutex<Vec<String>>>,
}

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        offer: server::PublicKeyOffer<'_>,
    ) -> Result<server::Auth, Self::Error> {
        self.offered
            .lock()
            .unwrap()
            .push(offer.public_key.fingerprint(HashAlg::Sha256).to_string());
        Ok(server::Auth::Accept)
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        assert_eq!(user, "test");
        self.verified
            .lock()
            .unwrap()
            .push(key.public_key.fingerprint(HashAlg::Sha256).to_string());
        Ok(server::Auth::Accept)
    }
}

fn new_key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()
}

async fn login(agent: Agent, fingerprint: String) -> (Config, Server) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let host = new_key();
    let pin = host.public_key().fingerprint(HashAlg::Sha256).to_string();
    let server = Server::default();
    let handler = server.clone();
    tokio::spawn(async move {
        let config = Arc::new(server::Config {
            keys: vec![host],
            ..Default::default()
        });
        let (socket, _) = listener.accept().await.unwrap();
        if let Ok(session) = server::run_stream(config, socket, handler).await {
            let _ = session.await;
        }
    });
    let config = Config {
        fingerprint: Some(pin),
        host: "127.0.0.1".into(),
        port,
        username: "test".into(),
        connect_timeout: Duration::from_secs(3),
        auth_timeout: Duration::from_secs(3),
        auth: AuthMethod::Agent { agent, fingerprint },
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(30),
            max_attempts: 2,
        },
    };
    (config, server)
}

#[derive(Clone)]
struct Signing(bool);

impl agent::Agent for Signing {
    async fn confirm_request(&self, message: agent::MessageType) -> bool {
        self.0 || !matches!(message, agent::MessageType::Sign)
    }
}

#[cfg(windows)]
async fn pair() -> (
    AgentClient<tokio::net::windows::named_pipe::NamedPipeClient>,
    tokio::net::windows::named_pipe::NamedPipeServer,
) {
    use tokio::net::windows::named_pipe::ServerOptions;

    let name = format!(r"\\.\pipe\rusterm-test-{:016x}", rand::random::<u64>());
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(&name)
        .unwrap();
    let client = AgentClient::connect_named_pipe(name).await.unwrap();
    server.connect().await.unwrap();
    (client, server)
}

#[cfg(not(windows))]
async fn pair() -> (
    AgentClient<tokio::io::DuplexStream>,
    tokio::io::DuplexStream,
) {
    let (client, server) = duplex(16384);
    (AgentClient::connect(client), server)
}

async fn fixture(allow_signing: bool) -> (Agent, Vec<String>) {
    let (send, receive) = async_channel::bounded(2);
    tokio::spawn(agent::serve(Box::pin(receive), Signing(allow_signing)));
    let (mut client, server) = pair().await;
    send.send(Ok(server)).await.unwrap();
    for _ in 0..2 {
        client.add_identity(&new_key(), &[]).await.unwrap();
    }
    let keys = Agent::Connected(client.into_inner()).keys().await.unwrap();
    assert_eq!(keys.len(), 2);
    assert!(keys.iter().all(|key| key.algorithm == "ssh-ed25519"));
    let (connection, server) = pair().await;
    send.send(Ok(server)).await.unwrap();
    let fingerprints = keys.into_iter().map(|key| key.fingerprint).collect();
    (Agent::Connected(connection.into_inner()), fingerprints)
}

#[tokio::test]
async fn only_the_chosen_key_is_offered_and_verified() {
    let (agent, keys) = fixture(true).await;
    let (config, server) = login(agent, keys[1].clone()).await;
    let session = SshSession::connect(config).await.unwrap();
    assert!(session.is_connected());
    assert_eq!(*server.offered.lock().unwrap(), keys[1..]);
    assert_eq!(*server.verified.lock().unwrap(), keys[1..]);
    session
        .disconnect(Disconnect::ByApplication, "done")
        .await
        .unwrap();
}

#[tokio::test]
async fn missing_key_never_falls_back_to_another_identity() {
    let (agent, _) = fixture(true).await;
    let missing = new_key()
        .public_key()
        .fingerprint(HashAlg::Sha256)
        .to_string();
    let (config, server) = login(agent, missing).await;
    assert!(matches!(
        SshSession::connect(config).await,
        Err(SshError::AgentKeyMissing)
    ));
    assert!(server.offered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn refused_signature_stops_after_one_offer() {
    let (agent, keys) = fixture(false).await;
    let (config, server) = login(agent, keys[1].clone()).await;
    assert!(matches!(
        SshSession::connect(config).await,
        Err(SshError::AgentSigningFailed)
    ));
    assert_eq!(*server.offered.lock().unwrap(), keys[1..]);
    assert!(server.verified.lock().unwrap().is_empty());
}

#[tokio::test]
async fn changed_host_stops_before_contacting_the_agent() {
    let (client, mut probe) = duplex(256);
    let (mut config, _) = login(Agent::Connected(Box::new(client)), String::new()).await;
    config.fingerprint = Some("changed".into());
    assert!(matches!(
        SshSession::connect(config).await,
        Err(SshError::HostKeyChanged { .. })
    ));
    assert_eq!(
        timeout(Duration::from_secs(1), probe.read(&mut [0]))
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn broken_agent_connection_does_not_offer_any_keys() {
    let (client, closed) = duplex(256);
    drop(closed);
    let (config, server) = login(Agent::Connected(Box::new(client)), String::new()).await;
    assert!(matches!(
        SshSession::connect(config).await,
        Err(SshError::AgentUnavailable)
    ));
    assert!(server.offered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn stalled_agent_uses_the_authentication_timeout() {
    let (client, _silent) = duplex(1024);
    let (mut config, _) = login(Agent::Connected(Box::new(client)), String::new()).await;
    config.auth_timeout = Duration::from_millis(100);
    assert!(matches!(
        SshSession::connect(config).await,
        Err(SshError::AuthenticationTimeout)
    ));
}
