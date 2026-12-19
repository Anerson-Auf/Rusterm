mod exchange;
use crate::{SshError, SshSession};
use russh::{Channel, ChannelMsg, ChannelReadHalf, ChannelWriteHalf, client::Msg};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::{Duration, timeout},
};
use tokio_util::bytes::Bytes;

/// The remote shell parses the exec request. Never pass arbitrary shell text as a session name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TmuxSession(String);

impl TmuxSession {
    pub fn new(name: &str) -> Option<Self> {
        if name.len() > 48
            || !name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return None;
        }
        Some(Self(name.to_owned()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

struct Terminal<'a> {
    cols: u16,
    rows: u16,
    tmux: Option<&'a TmuxSession>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tmux_name_is_one_non_option_word() {
        for name in [
            "",
            "-x",
            "_example",
            "name with space",
            "name\n",
            "x:y",
            "a.b",
            "x;",
            "$HOME",
            "*",
            "/tmp",
            "x'",
            "n\\",
            "α",
            &"x".repeat(49),
        ] {
            assert!(TmuxSession::new(name).is_none());
        }
        assert_eq!(TmuxSession::new("prod_05-db").unwrap().name(), "prod_05-db");
    }
}

pub struct Shell {
    pub input: ShellInput,
    pub output: ShellOutput,
}

pub struct ShellInput(ChannelWriteHalf<Msg>);
pub struct ShellOutput {
    reader: ChannelReadHalf,
    tmux: bool,
}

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
                .reader
                .wait()
                .await
                .ok_or(SshError::ChannelClosedUnexpectedly)?
            {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    return Ok(Some(data));
                }
                ChannelMsg::ExitStatus { exit_status } if self.tmux && exit_status != 0 => {
                    return Err(SshError::RequestRejected("tmux"));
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
    async fn start_channel(&self, pty: Option<Terminal<'_>>) -> Result<Channel<Msg>, SshError> {
        if !self.is_connected() {
            return Err(SshError::Disconnected);
        }
        let limit = Duration::from_secs(12);
        let mut channel = timeout(limit, self.handle.channel_open_session())
            .await
            .map_err(|_| SshError::ChannelOpenTimeout)??;
        let result = timeout(limit, async {
            if let Some(Terminal { cols, rows, tmux }) = pty {
                channel
                    .request_pty(true, "xterm-256color", cols.into(), rows.into(), 0, 0, &[])
                    .await?;
                accepted(&mut channel, "pty-req").await?;
                if let Some(name) = tmux {
                    let command = format!("tmux new-session -A -s {}", name.name());
                    channel.exec(true, command).await?;
                    accepted(&mut channel, "tmux").await
                } else {
                    channel.request_shell(true).await?;
                    accepted(&mut channel, "shell").await
                }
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
        self.open_terminal(cols, rows, None).await
    }

    pub async fn open_terminal(
        &self,
        cols: u16,
        rows: u16,
        tmux: Option<&TmuxSession>,
    ) -> Result<Shell, SshError> {
        let (reader, writer) = self
            .start_channel(Some(Terminal { cols, rows, tmux }))
            .await?
            .split();
        Ok(Shell {
            input: ShellInput(writer),
            output: ShellOutput {
                reader,
                tmux: tmux.is_some(),
            },
        })
    }

    pub async fn open_sftp(
        &self,
    ) -> Result<impl AsyncRead + AsyncWrite + Unpin + Send + use<>, SshError> {
        Ok(self.start_channel(None).await?.into_stream())
    }
}
