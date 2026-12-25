use russh::{client, keys::PublicKeyOrCertificate};
use tokio::sync::watch;

use crate::{errors::SshError, session::SessionState};
use std::sync::{Arc, OnceLock};

fn verify(expected: Option<&str>, actual: String) -> Result<(), SshError> {
    match expected {
        Some(pin) if pin == actual => Ok(()),
        Some(pin) => Err(SshError::HostKeyChanged {
            expected: pin.into(),
            actual,
        }),
        None => Err(SshError::UnknownHost(actual)),
    }
}

pub struct SshHandler {
    pub(crate) expected: Option<String>,
    pub(crate) rejected: Arc<OnceLock<SshError>>,
    pub(crate) failure: crate::transport::FailureSlot,
    pub(crate) state_sender: watch::Sender<SessionState>,
    pub(crate) routes: crate::forwarding::Routes,
}
impl client::Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let actual = server_public_key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        match verify(self.expected.as_deref(), actual) {
            Ok(()) => Ok(true),
            Err(error) => {
                let _ = self.rejected.set(error);
                Ok(false)
            }
        }
    }
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        address: &str,
        port: u32,
        origin: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        self.routes.offer(address, port, origin, channel, reply);
        Ok(())
    }

    async fn disconnected(
        &mut self,
        reason: client::DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        let _ = self.failure.set(crate::TransportFailure::from_ssh(reason));
        self.state_sender.send_replace(SessionState::Disconnected);
        Ok(())
    }
}

impl Drop for SshHandler {
    fn drop(&mut self) {
        self.state_sender.send_if_modified(|state| {
            let changed = *state != SessionState::Disconnected;
            *state = SessionState::Disconnected;
            changed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_matching_pin_is_trusted() {
        assert!(matches!(
            verify(None, "a".into()),
            Err(SshError::UnknownHost(_))
        ));
        assert!(matches!(
            verify(Some("b"), "a".into()),
            Err(SshError::HostKeyChanged { .. })
        ));
        assert!(verify(Some("a"), "a".into()).is_ok());
    }
}
