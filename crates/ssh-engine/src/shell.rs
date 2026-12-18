use crate::{SshError, SshSession};
use russh::{Channel, ChannelMsg, ChannelReadHalf, ChannelWriteHalf, client::Msg};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::{Duration, timeout},
};
use tokio_util::bytes::Bytes;

pub struct Shell {
    pub input: ShellInput,
    pub output: ShellOutput,
}

pub struct ShellInput(ChannelWriteHalf<Msg>);
pub struct ShellOutput(ChannelReadHalf);

impl ShellInput {
    pub async fn write(&self, bytes: Vec<u8>) -> Result<(), SshError> {
        Ok(self.0.data_bytes(bytes).await?)
    }
    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), SshError> {
        Ok(self.0.window_change(cols.into(), rows.into(), 0, 0).await?)
    }
    pub async fn close(&self) -> Result<(), SshError> {
        Ok(self.0.close().await?)
    }
}

impl ShellOutput {
    pub async fn read(&mut self) -> Option<Bytes> {
        self.recv().await.ok().flatten()
    }

    pub async fn recv(&mut self) -> Result<Option<Bytes>, SshError> {
        loop {
            match self
                .0
                .wait()
                .await
                .ok_or(SshError::ChannelClosedUnexpectedly)?
            {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    return Ok(Some(data));
                }
                ChannelMsg::Close | ChannelMsg::Eof => return Ok(None),
                _ => {}
            }
        }
    }
}

async fn accepted(channel: &mut Channel<Msg>, request: &'static str) -> Result<(), SshError> {
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(()),
            Some(ChannelMsg::Failure) => return Err(SshError::RequestRejected(request)),
            Some(ChannelMsg::WindowAdjusted { .. } | ChannelMsg::XonXoff { .. }) => {}
            _ => return Err(SshError::ChannelClosedUnexpectedly),
        }
    }
}

impl SshSession {
    async fn start_channel(&self, pty: Option<(u16, u16)>) -> Result<Channel<Msg>, SshError> {
        if !self.is_connected() {
            return Err(SshError::Disconnected);
        }
        let limit = Duration::from_secs(12);
        let mut channel = timeout(limit, self.handle.channel_open_session())
            .await
            .map_err(|_| SshError::ChannelOpenTimeout)??;
        let result = timeout(limit, async {
            if let Some((cols, rows)) = pty {
                channel
                    .request_pty(true, "xterm-256color", cols.into(), rows.into(), 0, 0, &[])
                    .await?;
                accepted(&mut channel, "pty-req").await?;
                channel.request_shell(true).await?;
                accepted(&mut channel, "shell").await
            } else {
                channel.request_subsystem(true, "sftp").await?;
                accepted(&mut channel, "sftp").await
            }
        })
        .await
        .unwrap_or(Err(SshError::ChannelOpenTimeout));
        if let Err(error) = result {
            let _ = self.close_channel(&channel).await;
            return Err(error);
        }
        Ok(channel)
    }

    pub async fn open_shell(&self, cols: u16, rows: u16) -> Result<Shell, SshError> {
        let (reader, writer) = self.start_channel(Some((cols, rows))).await?.split();
        Ok(Shell {
            input: ShellInput(writer),
            output: ShellOutput(reader),
        })
    }

    pub async fn open_sftp(
        &self,
    ) -> Result<impl AsyncRead + AsyncWrite + Unpin + Send + use<>, SshError> {
        Ok(self.start_channel(None).await?.into_stream())
    }
}
