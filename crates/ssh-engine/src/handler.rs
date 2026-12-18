use russh::{client, keys::PublicKeyOrCertificate};
use tokio::sync::watch;

use crate::session::SessionState;
pub struct SshHandler {
    pub(crate) state_sender: watch::Sender<SessionState>,
}
impl client::Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        println!("Server key: {:?}", server_public_key);

        Ok(true)
    }
    async fn disconnected(
        &mut self,
        _reason: client::DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        self.state_sender.send_replace(SessionState::Disconnected);
        Ok(())
    }
}
