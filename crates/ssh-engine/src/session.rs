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
    state_sender: watch::Sender<SessionState>,
    state: watch::Receiver<SessionState>,
}

impl SshSession {
    pub async fn connect(cfg: Config) -> Result<Self, SshError> {
        let (sender, receiver) = watch::channel(SessionState::Connecting);

        let ssh_config = Arc::new(client::Config {
            keepalive_interval: Some(cfg.keep_alive_cfg.interval),
            keepalive_max: cfg.keep_alive_cfg.max_attempts,
            ..Default::default()
        });

        let mut handle = timeout(
            cfg.connect_timeout,
            client::connect(
                ssh_config,
                (cfg.host, cfg.port),
                SshHandler {
                    state_sender: sender.clone(),
                },
            ),
        )
        .await
        .map_err(|_| SshError::ConnectionTimeout)?
        .map_err(SshError::ConnectionFailed)?;

        timeout(
            cfg.auth_timeout,
            cfg.auth.authenticate(&mut handle, &cfg.username),
        )
        .await
        .map_err(|_| SshError::AuthenticationTimeout)??;

        sender.send_if_modified(|state| {
            if *state == SessionState::Connecting {
                *state = SessionState::Connected;
                true
            } else {
                false
            }
        });

        Ok(Self {
            handle,
            state_sender: sender,
            state: receiver,
        })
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
                    return Err(SshError::DisconnectTimeout);
                }
            }
        }

        self.wait_disconnected().await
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
