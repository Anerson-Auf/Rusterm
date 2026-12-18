mod auth;
mod channel;
mod command;
mod config;
mod errors;
mod handler;
mod output;
mod session;

#[cfg(test)]
mod tests {
    use std::{future::pending, path::PathBuf, sync::Arc};

    use eyre::Result;

    use tokio::{
        sync::Notify,
        time::{Duration, sleep, timeout},
    };

    use crate::{
        auth::AuthMethod,
        command::CommandTermination,
        config::{Config, KeepAliveConfig},
        errors::SshError,
        output::{BufferedSink, CommandOutputSink, FileSink, OutputError},
        session::SessionState,
        session::SshSession,
    };
    use russh::Disconnect;
    use tokio_util::sync::CancellationToken;

    fn password() -> String {
        std::env::var("RUSTERM_TEST_PASSWORD").expect("RUSTERM_TEST_PASSWORD is not set")
    }

    fn create_config(auth: AuthMethod) -> Config {
        Config {
            host: std::env::var("RUSTERM_TEST_HOST").unwrap(),
            username: std::env::var("RUSTERM_TEST_USER").unwrap(),
            port: std::env::var("RUSTERM_TEST_PORT").map_or(22, |v| v.parse().unwrap()),
            auth_timeout: Duration::from_secs(15),
            connect_timeout: Duration::from_secs(10),
            auth,
            keep_alive_cfg: KeepAliveConfig {
                interval: Duration::from_secs(15),
                max_attempts: 3,
            },
        }
    }

    fn password_config() -> Config {
        create_config(AuthMethod::WithPassword {
            password: password(),
        })
    }

    fn private_key_config(filename: &str, passphrase: Option<String>) -> Config {
        create_config(AuthMethod::PrivateKey {
            path: PathBuf::from(std::env::var_os("RUSTERM_TEST_KEY_DIR").unwrap()).join(filename),
            passphrase,
        })
    }

    async fn create_session() -> Result<SshSession, SshError> {
        SshSession::connect(password_config()).await
    }

    #[tokio::test]
    async fn connect_with_password_test() -> Result<()> {
        create_session().await?;

        Ok(())
    }

    #[tokio::test]
    async fn connect_with_key_test() -> Result<()> {
        let config = private_key_config("rusterm_test", Some(password()));

        SshSession::connect(config).await?;

        Ok(())
    }

    #[tokio::test]
    async fn private_key_auth_success() -> Result<()> {
        let config = private_key_config("rusterm_unencrypted", None);

        SshSession::connect(config).await?;

        Ok(())
    }

    #[tokio::test]
    async fn encrypted_private_key_auth_success() -> Result<()> {
        let config = private_key_config("rusterm_encrypted", Some("rusterm-test-123".into()));

        SshSession::connect(config).await?;

        Ok(())
    }

    #[tokio::test]
    async fn private_key_exec_success() -> Result<()> {
        let config = private_key_config("rusterm_unencrypted", None);

        let session = SshSession::connect(config).await?;

        let output = session.call("whoami", CancellationToken::new()).await?;

        assert!(output.success());
        assert_eq!(output.stdout_text().trim(), std::env::var("RUSTERM_TEST_USER").unwrap());

        Ok(())
    }

    #[tokio::test]
    async fn private_key_wrong_passphrase() {
        let config = private_key_config("rusterm_encrypted", Some("wrong-passphrase".into()));

        assert!(matches!(
            SshSession::connect(config).await,
            Err(SshError::PrivateKeyLoadFailed(_))
        ));
    }

    #[tokio::test]
    async fn private_key_missing_passphrase() {
        let config = private_key_config("rusterm_encrypted", None);

        assert!(matches!(
            SshSession::connect(config).await,
            Err(SshError::PrivateKeyLoadFailed(_))
        ));
    }

    #[tokio::test]
    async fn private_key_file_not_found() {
        let config = private_key_config("rusterm_nonexistent", None);

        assert!(matches!(
            SshSession::connect(config).await,
            Err(SshError::PrivateKeyLoadFailed(_))
        ));
    }

    #[tokio::test]
    async fn private_key_corrupted() {
        let config = private_key_config("rusterm_corrupted", None);

        assert!(matches!(
            SshSession::connect(config).await,
            Err(SshError::PrivateKeyLoadFailed(_))
        ));
    }

    #[tokio::test]
    async fn private_key_unauthorized() {
        let config = private_key_config("rusterm_unauthorized", None);

        assert!(matches!(
            SshSession::connect(config).await,
            Err(SshError::AuthenticationRejected)
        ));
    }

    #[tokio::test]
    async fn public_key_instead_of_private() {
        let config = private_key_config("rusterm_test.pub", None);

        assert!(matches!(
            SshSession::connect(config).await,
            Err(SshError::PrivateKeyLoadFailed(_))
        ));
    }

    #[tokio::test]
    async fn input_output_test() -> Result<()> {
        let session = create_session().await?;

        let (files, directory, uptime) = tokio::try_join!(
            session.call("ls -la", CancellationToken::new()),
            session.call("pwd", CancellationToken::new()),
            session.call("uptime", CancellationToken::new()),
        )?;

        assert!(files.success());
        assert!(directory.success());
        assert!(uptime.success());

        assert!(!files.output.is_empty());
        assert!(!directory.output.is_empty());
        assert!(!uptime.output.is_empty());

        println!("{}", files.stdout_text());
        println!("{}", directory.stdout_text());
        println!("{}", uptime.stdout_text());

        Ok(())
    }

    #[tokio::test]
    async fn mkdir_test() -> Result<()> {
        let session = create_session().await?;

        let result = session
            .call(
                "dir=$(mktemp -d) || exit 1; \
                 test -d \"$dir\"; \
                 status=$?; \
                 rmdir \"$dir\" || exit 1; \
                 test ! -e \"$dir\" || exit 1; \
                 exit \"$status\"",
                CancellationToken::new(),
            )
            .await?;

        assert!(result.success());

        Ok(())
    }

    #[tokio::test]
    async fn command_stdout() -> Result<()> {
        let session = create_session().await?;

        let result = session
            .call("printf hello", CancellationToken::new())
            .await?;

        assert!(result.success());
        assert_eq!(result.output, b"hello");
        assert!(result.err.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn command_stderr() -> Result<()> {
        let session = create_session().await?;

        let result = session
            .call("printf error >&2", CancellationToken::new())
            .await?;

        assert!(result.success());
        assert!(result.output.is_empty());
        assert_eq!(result.err, b"error");

        Ok(())
    }

    #[tokio::test]
    async fn command_nonzero_exit_status() -> Result<()> {
        let session = create_session().await?;

        let result = session.call("exit 42", CancellationToken::new()).await?;

        assert!(!result.success());
        assert_eq!(result.exit_status(), Some(42));

        assert!(matches!(
            result.completion.termination,
            CommandTermination::Completed
        ));

        Ok(())
    }

    #[tokio::test]
    async fn command_preserves_binary_output() -> Result<()> {
        let session = create_session().await?;

        let result = session
            .call(r"printf '\000\001\377'", CancellationToken::new())
            .await?;

        assert!(result.success());
        assert_eq!(result.output, vec![0, 1, 255]);

        Ok(())
    }

    #[tokio::test]
    async fn command_empty_output() -> Result<()> {
        let session = create_session().await?;

        let result = session.call("true", CancellationToken::new()).await?;

        assert!(result.success());
        assert!(result.output.is_empty());
        assert!(result.err.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn token_test() -> Result<()> {
        let session = create_session().await?;

        let token = CancellationToken::new();
        let cancel = token.clone();

        let canceller = tokio::spawn(async move {
            sleep(Duration::from_secs(1)).await;
            cancel.cancel();
        });

        let result = timeout(Duration::from_secs(20), session.call("sleep 60", token)).await;

        canceller.abort();

        let result = result??;

        assert!(result.completion.is_cancelled());
        assert!(!result.success());

        Ok(())
    }

    #[tokio::test]
    async fn cancels_before_execution() -> Result<()> {
        let session = create_session().await?;
        let token = CancellationToken::new();

        token.cancel();

        let result = session.call("echo hello", token).await?;

        assert!(result.completion.is_cancelled());
        assert!(result.output.is_empty());
        assert!(result.err.is_empty());
        assert!(result.completion.exit.is_none());
        assert!(result.completion.close_error.is_none());

        Ok(())
    }

    #[tokio::test]
    async fn streams_to_buffered_sink() -> Result<()> {
        let session = create_session().await?;
        let mut sink = BufferedSink::new();

        let completion = session
            .call_stream(
                "printf hello; printf error >&2",
                CancellationToken::new(),
                &mut sink,
            )
            .await?;

        let (stdout, stderr) = sink.into_parts();

        assert!(completion.success());
        assert_eq!(stdout, b"hello");
        assert_eq!(stderr, b"error");

        Ok(())
    }

    #[tokio::test]
    async fn streams_to_file_sink() -> Result<()> {
        let session = create_session().await?;

        let dir = tempfile::tempdir()?;

        let out = dir.path().join("stdout.txt");
        let err = dir.path().join("stderr.txt");

        let mut sink = FileSink::new(&out, &err).await?;

        let completion = session
            .call_stream(
                "printf hello; printf error >&2",
                CancellationToken::new(),
                &mut sink,
            )
            .await?;

        assert!(completion.success());

        drop(sink);

        assert_eq!(tokio::fs::read(&out).await?, b"hello");

        assert_eq!(tokio::fs::read(&err).await?, b"error");

        Ok(())
    }

    #[tokio::test]
    async fn streaming_respects_output_limit() -> Result<()> {
        let session = create_session().await?;
        let mut sink = BufferedSink::with_limit(4);

        let completion = session
            .call_stream("printf 123456789", CancellationToken::new(), &mut sink)
            .await?;

        assert!(completion.limit_exceeded());
        assert!(!completion.success());

        let (stdout, stderr) = sink.into_parts();

        assert!(stdout.len() + stderr.len() <= 4);

        Ok(())
    }

    struct CancellingSink {
        inner: BufferedSink,
        token: CancellationToken,
    }

    impl CommandOutputSink for CancellingSink {
        async fn write_out(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
            self.inner.write_out(bytes).await?;
            self.token.cancel();

            Ok(())
        }

        async fn write_err(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
            self.inner.write_err(bytes).await
        }

        async fn flush(&mut self) -> Result<(), OutputError> {
            self.inner.flush().await
        }
    }

    #[tokio::test]
    async fn cancellation_preserves_partial_output() -> Result<()> {
        let session = create_session().await?;
        let token = CancellationToken::new();

        let mut sink = CancellingSink {
            inner: BufferedSink::new(),
            token: token.clone(),
        };

        let completion = timeout(
            Duration::from_secs(20),
            session.call_stream("printf hello; sleep 10", token, &mut sink),
        )
        .await??;

        assert!(completion.is_cancelled());

        let (stdout, _) = sink.inner.into_parts();

        assert!(!stdout.is_empty());
        assert!(b"hello".starts_with(&stdout));

        Ok(())
    }

    #[tokio::test]
    async fn session_survives_command_cancellation() -> Result<()> {
        let session = create_session().await?;
        let token = CancellationToken::new();

        let mut sink = CancellingSink {
            inner: BufferedSink::new(),
            token: token.clone(),
        };

        let completion = timeout(
            Duration::from_secs(20),
            session.call_stream("printf started; sleep 10", token, &mut sink),
        )
        .await??;

        assert!(completion.is_cancelled());

        let result = timeout(
            Duration::from_secs(20),
            session.call("printf alive", CancellationToken::new()),
        )
        .await??;

        assert!(result.success());
        assert_eq!(result.output, b"alive");

        Ok(())
    }

    struct BlockingSink {
        entered: Arc<Notify>,
    }

    impl CommandOutputSink for BlockingSink {
        async fn write_out(&mut self, _: &[u8]) -> Result<(), OutputError> {
            self.entered.notify_one();

            pending::<Result<(), OutputError>>().await
        }

        async fn write_err(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Ok(())
        }

        async fn flush(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn cancels_blocked_sink_write() -> Result<()> {
        let session = create_session().await?;
        let token = CancellationToken::new();

        let entered = Arc::new(Notify::new());

        let mut sink = BlockingSink {
            entered: entered.clone(),
        };

        let cancel_token = token.clone();

        let canceller = tokio::spawn(async move {
            entered.notified().await;
            cancel_token.cancel();
        });

        let result = timeout(
            Duration::from_secs(20),
            session.call_stream("printf hello", token, &mut sink),
        )
        .await;

        canceller.abort();

        let completion = result??;

        assert!(completion.is_cancelled());

        Ok(())
    }

    struct FailingSink;

    impl CommandOutputSink for FailingSink {
        async fn write_out(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Err(OutputError::IOError(std::io::Error::other(
                "simulated write failure",
            )))
        }

        async fn write_err(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Ok(())
        }

        async fn flush(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn handles_sink_failure() -> Result<()> {
        let session = create_session().await?;
        let mut sink = FailingSink;

        let completion = session
            .call_stream("printf hello", CancellationToken::new(), &mut sink)
            .await?;

        assert!(!completion.success());

        assert!(matches!(
            completion.termination,
            CommandTermination::OutputFailed(OutputError::IOError(_))
        ));

        Ok(())
    }

    struct FlushFailingSink;

    impl CommandOutputSink for FlushFailingSink {
        async fn write_out(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Ok(())
        }

        async fn write_err(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Ok(())
        }

        async fn flush(&mut self) -> Result<(), OutputError> {
            Err(OutputError::IOError(std::io::Error::other(
                "simulated flush failure",
            )))
        }
    }

    #[tokio::test]
    async fn handles_sink_flush_failure() -> Result<()> {
        let session = create_session().await?;
        let mut sink = FlushFailingSink;

        let completion = session
            .call_stream("printf hello", CancellationToken::new(), &mut sink)
            .await?;

        assert_eq!(completion.exit_status(), Some(0));
        assert!(!completion.success());

        assert!(matches!(
            completion.termination,
            CommandTermination::Completed
        ));

        assert!(matches!(
            completion.flush_error,
            Some(OutputError::IOError(_))
        ));

        Ok(())
    }

    struct BlockingFlushSink;

    impl CommandOutputSink for BlockingFlushSink {
        async fn write_out(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Ok(())
        }

        async fn write_err(&mut self, _: &[u8]) -> Result<(), OutputError> {
            Ok(())
        }

        async fn flush(&mut self) -> Result<(), OutputError> {
            pending::<Result<(), OutputError>>().await
        }
    }

    #[tokio::test]
    async fn handles_sink_flush_timeout() -> Result<()> {
        let session = create_session().await?;
        let mut sink = BlockingFlushSink;

        let completion = timeout(
            Duration::from_secs(20),
            session.call_stream("printf hello", CancellationToken::new(), &mut sink),
        )
        .await??;

        assert_eq!(completion.exit_status(), Some(0));
        assert!(!completion.success());

        assert!(matches!(
            completion.flush_error,
            Some(OutputError::FlushTimeout)
        ));

        Ok(())
    }

    #[tokio::test]
    async fn session_state_after_connect() -> Result<()> {
        let session = create_session().await?;

        assert_eq!(session.state(), SessionState::Connected);
        assert!(session.is_connected());
        assert!(!session.is_closed());

        Ok(())
    }

    #[tokio::test]
    async fn session_subscription_initial_state() -> Result<()> {
        let session = create_session().await?;
        let receiver = session.subscribe();

        assert_eq!(*receiver.borrow(), SessionState::Connected);

        Ok(())
    }

    #[tokio::test]
    async fn session_graceful_disconnect() -> Result<()> {
        let session = create_session().await?;

        session
            .disconnect(Disconnect::ByApplication, "Test disconnect")
            .await?;

        assert_eq!(session.state(), SessionState::Disconnected);
        assert!(!session.is_connected());

        Ok(())
    }

    #[tokio::test]
    async fn session_disconnect_notification() -> Result<()> {
        let session = create_session().await?;
        let mut receiver = session.subscribe();

        session
            .disconnect(Disconnect::ByApplication, "Notification test")
            .await?;

        let state = timeout(
            Duration::from_secs(5),
            receiver.wait_for(|state| *state == SessionState::Disconnected),
        )
        .await??;

        assert_eq!(*state, SessionState::Disconnected);

        Ok(())
    }

    #[tokio::test]
    async fn session_multiple_subscribers() -> Result<()> {
        let session = create_session().await?;

        let mut receiver1 = session.subscribe();
        let mut receiver2 = session.subscribe();
        let mut receiver3 = session.subscribe();

        session
            .disconnect(Disconnect::ByApplication, "Subscribers test")
            .await?;

        let (state1, state2, state3) = timeout(Duration::from_secs(5), async {
            tokio::try_join!(
                receiver1.wait_for(|state| { *state == SessionState::Disconnected }),
                receiver2.wait_for(|state| { *state == SessionState::Disconnected }),
                receiver3.wait_for(|state| { *state == SessionState::Disconnected }),
            )
        })
        .await??;

        assert_eq!(*state1, SessionState::Disconnected);
        assert_eq!(*state2, SessionState::Disconnected);
        assert_eq!(*state3, SessionState::Disconnected);

        Ok(())
    }

    #[tokio::test]
    async fn session_repeated_disconnect() -> Result<()> {
        let session = create_session().await?;

        session
            .disconnect(Disconnect::ByApplication, "First disconnect")
            .await?;

        session
            .disconnect(Disconnect::ByApplication, "Second disconnect")
            .await?;

        assert_eq!(session.state(), SessionState::Disconnected);
        assert!(!session.is_connected());

        Ok(())
    }

    #[tokio::test]
    async fn session_concurrent_disconnect() -> Result<()> {
        let session = create_session().await?;

        timeout(Duration::from_secs(15), async {
            tokio::try_join!(
                session.disconnect(Disconnect::ByApplication, "Concurrent disconnect 1",),
                session.disconnect(Disconnect::ByApplication, "Concurrent disconnect 2",),
                session.disconnect(Disconnect::ByApplication, "Concurrent disconnect 3",),
            )
        })
        .await??;

        assert_eq!(session.state(), SessionState::Disconnected);
        assert!(!session.is_connected());

        Ok(())
    }

    #[tokio::test]
    async fn session_wait_disconnected() -> Result<()> {
        let session = create_session().await?;

        timeout(Duration::from_secs(15), async {
            tokio::try_join!(
                session.wait_disconnected(),
                session.disconnect(Disconnect::ByApplication, "Wait disconnect test",),
            )
        })
        .await??;

        assert_eq!(session.state(), SessionState::Disconnected);

        Ok(())
    }

    #[tokio::test]
    async fn session_state_after_command() -> Result<()> {
        let session = create_session().await?;

        let result = session
            .call("printf alive", CancellationToken::new())
            .await?;

        assert!(result.success());
        assert_eq!(result.output, b"alive");

        assert_eq!(session.state(), SessionState::Connected);
        assert!(session.is_connected());

        Ok(())
    }

    #[tokio::test]
    async fn session_state_after_command_failure() -> Result<()> {
        let session = create_session().await?;

        let result = session.call("exit 42", CancellationToken::new()).await?;

        assert!(!result.success());
        assert_eq!(result.exit_status(), Some(42));

        assert_eq!(session.state(), SessionState::Connected);
        assert!(session.is_connected());

        let result = session
            .call("printf alive", CancellationToken::new())
            .await?;

        assert!(result.success());
        assert_eq!(result.output, b"alive");

        Ok(())
    }
}
