use std::sync::Arc;

use russh::{
    Disconnect,
    client::{self, Handle},
};

use tokio::{
    sync::watch,
    time::{Duration, timeout},
};

use crate::{config::Config, errors::SshError, handler::SshHandler};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Connecting,
    Connected,
    Disconnecting,
    Disconnected,
}

pub struct SshSession {
    pub(crate) handle: Handle<SshHandler>,
    host_fingerprint: String,
    failure: crate::transport::FailureSlot,
    state_sender: watch::Sender<SessionState>,
    state: watch::Receiver<SessionState>,
    pub(crate) routes: crate::forwarding::Routes,
}

impl SshSession {
    pub async fn connect(cfg: Config<impl Into<crate::AuthMethod>>) -> Result<Self, SshError> {
        Self::connect_with(cfg, || async {}).await
    }

    pub async fn connect_with<F: Future<Output = ()>>(
        cfg: Config<impl Into<crate::AuthMethod>>,
        authenticating: impl FnOnce() -> F,
    ) -> Result<Self, SshError> {
        Self::connect_with_prompts(cfg, authenticating, None, None).await
    }

    pub async fn connect_with_prompts<F: Future<Output = ()>>(
        cfg: Config<impl Into<crate::AuthMethod>>,
        authenticating: impl FnOnce() -> F,
        ask: Option<&(dyn Fn(crate::Challenge) -> bool + Sync)>,
        via: Option<&Self>,
    ) -> Result<Self, SshError> {
        let (sender, mut receiver) = watch::channel(SessionState::Connecting);

        let ssh_config = Arc::new(client::Config {
            // A keystroke can follow unacknowledged SFTP data on the same socket.
            nodelay: true,
            keepalive_interval: (!cfg.keep_alive_cfg.interval.is_zero())
                .then_some(cfg.keep_alive_cfg.interval),
            keepalive_max: cfg.keep_alive_cfg.max_attempts,
            // Accept larger channel messages so a bulk reply takes fewer turns
            // through the SSH reader. The peer still sets our send limit.
            maximum_packet_size: 63 * 1024,
            ..Default::default()
        });

        let routes = crate::forwarding::Routes::default();
        let rejected = Arc::new(std::sync::OnceLock::new());
        let failure = crate::transport::FailureSlot::default();
        let handler = SshHandler {
            expected: cfg.fingerprint.clone(),
            rejected: rejected.clone(),
            failure: failure.clone(),
            state_sender: sender.clone(),
            routes: routes.clone(),
        };
        let open = async {
            let result = if let Some(jump) = via {
                if !jump.is_connected() {
                    return Err(SshError::JumpClosed);
                }
                let channel = jump
                    .handle
                    .channel_open_direct_tcpip(cfg.host, cfg.port.into(), "127.0.0.1", 0)
                    .await
                    .map_err(SshError::JumpFailed)?;
                client::connect_stream(ssh_config, channel.into_stream(), handler).await
            } else {
                let socket = if let Some(proxy) = crate::Proxy::configured()? {
                    proxy
                        .open(&cfg.host, cfg.port)
                        .await
                        .map_err(|_| SshError::ProxyFailed)?
                } else {
                    tokio::net::TcpStream::connect((cfg.host, cfg.port))
                        .await
                        .map_err(|e| SshError::ConnectionFailed(e.into()))?
                };
                let stream = crate::transport::Transport::new(
                    socket,
                    ssh_config.keepalive_interval,
                    failure.clone(),
                );
                client::connect_stream(ssh_config, stream, handler).await
            };
            result.map_err(|error| match rejected.get() {
                Some(SshError::UnknownHost(actual)) => SshError::UnknownHost(actual.clone()),
                Some(SshError::HostKeyChanged { expected, actual }) => SshError::HostKeyChanged {
                    expected: expected.clone(),
                    actual: actual.clone(),
                },
                _ if via.is_some() => SshError::JumpFailed(error),
                _ => SshError::ConnectionFailed(error),
            })
        };
        let mut handle = timeout(cfg.connect_timeout, open)
            .await
            .map_err(|_| SshError::ConnectionTimeout)??;

        authenticating().await;
        let next = timeout(
            cfg.auth_timeout,
            cfg.auth.into().authenticate(&mut handle, &cfg.username),
        )
        .await
        .map_err(|_| SshError::AuthenticationTimeout)??;

        if matches!(next, crate::auth::Next::Prompt) {
            let ask = ask.ok_or(SshError::AuthenticationRejected)?;
            let login = crate::challenge::exchange(&mut handle, &cfg.username, ask);
            tokio::select! {
                _ = receiver.changed() => return Err(SshError::Disconnected),
                result = timeout(Duration::from_secs(120), login) => {
                    result.map_err(|_| SshError::AuthenticationTimeout)??;
                }
            }
        }

        let connected = sender.send_if_modified(|state| {
            if *state == SessionState::Connecting {
                *state = SessionState::Connected;
                true
            } else {
                false
            }
        });

        if !connected || handle.is_closed() {
            return Err(SshError::Disconnected);
        }
        Ok(Self {
            handle,
            failure,
            host_fingerprint: cfg.fingerprint.ok_or(SshError::Disconnected)?,
            state_sender: sender,
            state: receiver,
            routes,
        })
    }

    pub fn host_fingerprint(&self) -> &str {
        &self.host_fingerprint
    }

    pub fn transport_failure(&self) -> Option<crate::TransportFailure> {
        self.failure.get().copied()
    }

    /// Measure one round trip on the authenticated SSH transport.
    pub async fn ping(&self) -> Option<Duration> {
        if !self.is_connected() {
            return None;
        }
        let start = std::time::Instant::now();
        self.handle.send_ping().await.ok()?;
        self.is_connected().then(|| start.elapsed())
    }

    pub async fn wait_disconnected(&self) -> Result<(), SshError> {
        let mut receiver = self.subscribe();

        timeout(
            Duration::from_secs(5),
            receiver.wait_for(|state| *state == SessionState::Disconnected),
        )
        .await
        .map_err(|_| SshError::DisconnectTimeout)?
        .map_err(|_| SshError::StateChannelClosed)?;

        Ok(())
    }

    pub async fn disconnect(&self, reason: Disconnect, desc: &str) -> Result<(), SshError> {
        let changed = self.state_sender.send_if_modified(|state| {
            if *state == SessionState::Connected {
                *state = SessionState::Disconnecting;
                true
            } else {
                false
            }
        });

        if changed {
            match timeout(
                Duration::from_secs(5),
                self.handle.disconnect(reason, desc, "ru"),
            )
            .await
            {
                Ok(Ok(())) => {}

                Ok(Err(error)) => {
                    self.restore_connection_state();

                    return Err(SshError::DisconnectFailed(error));
                }

                Err(_) => {
                    self.restore_connection_state();
                    return Err(SshError::DisconnectTimeout);
                }
            }
        }

        let result = self.wait_disconnected().await;
        if changed && result.is_err() {
            self.restore_connection_state();
        }
        result
    }

    fn restore_connection_state(&self) {
        self.state_sender.send_if_modified(|state| {
            if *state != SessionState::Disconnecting {
                return false;
            }

            *state = if self.handle.is_closed() {
                SessionState::Disconnected
            } else {
                SessionState::Connected
            };

            true
        });
    }
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub fn is_connected(&self) -> bool {
        self.state() == SessionState::Connected && !self.handle.is_closed()
    }
    pub fn state(&self) -> SessionState {
        *self.state.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<SessionState> {
        self.state.clone()
    }
}
