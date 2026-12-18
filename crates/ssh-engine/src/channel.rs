use russh::{Channel, client::Msg};
use tokio::time::{Duration, timeout};

use crate::{errors::SshError, session::SshSession};

impl SshSession {
    pub async fn close_channel(&self, channel: &Channel<Msg>) -> Result<(), SshError> {
        timeout(Duration::from_secs(3), channel.close())
            .await
            .map_err(|_| SshError::ChannelCloseTimeout)?
            .map_err(SshError::ChannelCloseFailed)?;

        Ok(())
    }
}
