use super::accepted;
use crate::{SshError, SshSession};
use russh::ChannelMsg;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    time::{Duration, timeout},
};
use tokio_util::sync::CancellationToken;

impl SshSession {
    /// Exchange bytes over an exec channel without a PTY. The caller constructs the command.
    pub async fn exchange(
        &self,
        command: &str,
        mut stream: DuplexStream,
        cancel: CancellationToken,
    ) -> Result<(), SshError> {
        if !self.is_connected() || cancel.is_cancelled() {
            return Err(SshError::Disconnected);
        }
        let mut channel = timeout(Duration::from_secs(10), self.handle.channel_open_session())
            .await
            .map_err(|_| SshError::ChannelOpenTimeout)??;
        let run = async {
            timeout(Duration::from_secs(12), async {
                channel.exec(true, command).await?;
                accepted(&mut channel, "exec").await
            })
            .await
            .map_err(|_| SshError::CommandExecutionTimeout)??;
            let mut chunk = [0; 16384];
            let mut sent = false;
            let mut status = None;
            let mut eof = false;
            loop {
                tokio::select! {
                    n=stream.read(&mut chunk),if !sent=>{
                        let n=n.map_err(|_|SshError::ChannelClosedUnexpectedly)?;
                        if n==0{
                            channel.eof().await?;
                            sent=true;
                        }else{
                            channel.data_bytes(chunk[..n].to_vec()).await?;
                        }
                    }
                    msg=channel.wait()=>match msg {
                        Some(ChannelMsg::Data{data})=>{
                            if eof{return Err(SshError::ChannelClosedUnexpectedly);}
                            stream.write_all(&data).await.map_err(|_|SshError::ChannelClosedUnexpectedly)?;
                        }
                        Some(ChannelMsg::ExitStatus{exit_status})=>status=Some(exit_status),
                        Some(ChannelMsg::ExitSignal{..}|ChannelMsg::Failure)=>return Err(SshError::CommandRejected),
                        Some(ChannelMsg::Eof)=>{
                            eof=true;
                            let _=stream.shutdown().await;
                        }
                        Some(ChannelMsg::Close)|None=>break,
                        _=>{}
                    }
                }
            }
            if status == Some(0) {
                Ok(())
            } else {
                Err(SshError::CommandRejected)
            }
        };
        let result = tokio::select! {
            biased;
            _=cancel.cancelled()=>Err(SshError::Disconnected),
            r=run=>r,
        };
        let _ = self.close_channel(&channel).await;
        result
    }
}
