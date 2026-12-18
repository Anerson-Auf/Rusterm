use russh::ChannelMsg;
use tokio::time::{Duration, timeout};

use tokio_util::sync::CancellationToken;

use crate::{
    command::{CommandCompletion, CommandExit, CommandOutput, CommandTermination},
    errors::SshError,
    output::{BufferedSink, CommandOutputSink, OutputError},
    session::SshSession,
};

impl SshSession {
    fn cancelled_completion(close_error: Option<SshError>) -> CommandCompletion {
        CommandCompletion {
            exit: None,
            termination: CommandTermination::Cancelled,
            close_error,
            flush_error: None,
        }
    }

    fn output_termination(error: OutputError) -> CommandTermination {
        match error {
            OutputError::LimitExceeded => CommandTermination::OutputLimitExceeded,

            error => CommandTermination::OutputFailed(error),
        }
    }

    pub async fn call_stream<S: CommandOutputSink>(
        &self,
        command: &str,
        cancellation: CancellationToken,
        sink: &mut S,
    ) -> Result<CommandCompletion, SshError> {
        if cancellation.is_cancelled() {
            return Ok(Self::cancelled_completion(None));
        }

        let opening = timeout(Duration::from_secs(10), self.handle.channel_open_session());

        tokio::pin!(opening);

        let mut channel = tokio::select! {
            biased;

            _ = cancellation.cancelled() => {
                let close_error = match opening.await {
                    Ok(Ok(channel)) => {
                        self.close_channel(&channel).await.err()
                    }
                    Ok(Err(_)) | Err(_) => None,
                };

                return Ok(Self::cancelled_completion(close_error));
            }

            result = &mut opening => {
                result
                    .map_err(|_| SshError::ChannelOpenTimeout)?
                    .map_err(SshError::ChannelOpenFailed)?
            }
        };

        let execution = tokio::select! {
            biased;

            _ = cancellation.cancelled() => None,

            result = timeout(
                Duration::from_secs(10),
                channel.exec(true, command),
            ) => Some(result),
        };

        match execution {
            None => {
                let close_error = self.close_channel(&channel).await.err();

                return Ok(Self::cancelled_completion(close_error));
            }

            Some(Err(_)) => {
                let _ = self.close_channel(&channel).await;

                return Err(SshError::CommandExecutionTimeout);
            }

            Some(Ok(Err(error))) => {
                let _ = self.close_channel(&channel).await;

                return Err(SshError::CommandExecutionFailed(error));
            }

            Some(Ok(Ok(()))) => {}
        }

        let mut exit = None;

        let termination = loop {
            tokio::select! {
                biased;

                _ = cancellation.cancelled() => {
                    break CommandTermination::Cancelled;
                }

                message = channel.wait() => {
                    let Some(message) = message else {
                        break CommandTermination::ChannelClosedUnexpectedly;
                    };

                    match message {
                        ChannelMsg::Data { data } => {
                            let result = tokio::select! {
                                biased;

                                _ = cancellation.cancelled() => {
                                    break CommandTermination::Cancelled;
                                }

                                result = sink.write_out(&data) => result,
                            };

                            if let Err(error) = result {
                                break Self::output_termination(error);
                            }
                        }

                        ChannelMsg::ExtendedData { data, ext: 1 } => {
                            let result = tokio::select! {
                                biased;

                                _ = cancellation.cancelled() => {
                                    break CommandTermination::Cancelled;
                                }

                                result = sink.write_err(&data) => result,
                            };

                            if let Err(error) = result {
                                break Self::output_termination(error);
                            }
                        }

                        ChannelMsg::ExitStatus { exit_status } => {
                            exit = Some(CommandExit::Status(exit_status));
                        }

                        ChannelMsg::ExitSignal {
                            signal_name,
                            core_dumped,
                            error_message,
                            ..
                        } => {
                            exit = Some(CommandExit::Signal {
                                signal: format!("{signal_name:?}"),
                                core_dumped,
                                error_message,
                            });
                        }

                        ChannelMsg::Failure => {
                            break CommandTermination::CommandRejected;
                        }

                        ChannelMsg::Close => {
                            break CommandTermination::Completed;
                        }

                        ChannelMsg::Success | ChannelMsg::Eof => {}

                        _ => {}
                    }
                }
            }
        };

        let close_error = if matches!(termination, CommandTermination::Completed) {
            None
        } else {
            self.close_channel(&channel).await.err()
        };

        let flush_error = match timeout(Duration::from_secs(3), sink.flush()).await {
            Ok(result) => result.err(),
            Err(_) => Some(OutputError::FlushTimeout),
        };

        Ok(CommandCompletion {
            exit,
            termination,
            close_error,
            flush_error,
        })
    }

    pub async fn call(
        &self,
        command: &str,
        cancellation: CancellationToken,
    ) -> Result<CommandOutput, SshError> {
        let mut sink = BufferedSink::new();

        let completion = self.call_stream(command, cancellation, &mut sink).await?;

        let (output, err) = sink.into_parts();

        Ok(CommandOutput {
            output,
            err,
            completion,
        })
    }
}
