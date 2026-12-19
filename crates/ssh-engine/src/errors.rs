use thiserror::Error;

#[derive(Debug, Error)]
pub enum SshError {
    #[error("Unknown SSH host key: {0}")]
    UnknownHost(String),
    #[error("SSH host key changed! Expected {expected}, received {actual}")]
    HostKeyChanged { expected: String, actual: String },
    #[error("SSH request rejected: {0}")]
    RequestRejected(&'static str),
    #[error("SSH channel failed: {0}")]
    Channel(#[from] russh::Error),
    #[error("could not contact the SSH agent")]
    AgentUnavailable,
    #[error("the selected key is missing from the SSH agent")]
    AgentKeyMissing,
    #[error("the SSH agent could not sign the login request")]
    AgentSigningFailed,
    #[error("saved password unavailable for this login")]
    PasswordUnavailable,
    #[error("invalid SSH user certificate")]
    CertificateInvalid,
    #[error("Private key reader stopped")]
    KeyReaderStopped,

    #[error("invalid SSH proxy or tunnel refused")]
    ProxyFailed,

    #[error("connection timed out")]
    ConnectionTimeout,

    #[error("SSH jump server is no longer connected")]
    JumpClosed,

    #[error("connection through the SSH jump server failed: {0}")]
    JumpFailed(#[source] russh::Error),

    #[error("connection failed: {0}")]
    ConnectionFailed(#[source] russh::Error),

    #[error("authentication timed out")]
    AuthenticationTimeout,

    #[error("invalid keyboard-interactive challenge")]
    InvalidChallenge,

    #[error("authentication rejected")]
    AuthenticationRejected,

    #[error("authentication failed: {0}")]
    AuthenticationFailed(#[source] russh::Error),

    #[error("failed to load private key: {0}")]
    PrivateKeyLoadFailed(#[source] russh::keys::Error),

    #[error("channel opening timed out")]
    ChannelOpenTimeout,

    #[error("failed to open channel: {0}")]
    ChannelOpenFailed(#[source] russh::Error),

    #[error("command execution failed: {0}")]
    CommandExecutionFailed(#[source] russh::Error),

    #[error("server rejected command execution request")]
    CommandRejected,

    #[error("failed to disconnect: {0}")]
    DisconnectFailed(#[source] russh::Error),

    #[error("channel closed unexpectedly")]
    ChannelClosedUnexpectedly,

    #[error("session disconnected")]
    Disconnected,

    #[error("channel close timeout")]
    CancelledTimeout,

    #[error("channel close error: {0}")]
    ChannelCloseFailed(russh::Error),

    #[error("channel closed")]
    Cancelled,

    #[error("output limit")]
    OutputLimitExceeded,

    #[error("command execution request timed out")]
    CommandExecutionTimeout,

    #[error("channel close timed out")]
    ChannelCloseTimeout,

    #[error("disconnect request timeout")]
    DisconnectTimeout,

    #[error("session state channel closed")]
    StateChannelClosed,
}

impl SshError {
    pub fn is_network_connect_error(&self) -> bool {
        use std::io::ErrorKind;
        match self {
            Self::ConnectionTimeout
            | Self::ConnectionFailed(
                russh::Error::ConnectionTimeout
                | russh::Error::InactivityTimeout
                | russh::Error::HUP,
            ) => true,
            Self::ConnectionFailed(russh::Error::IO(error)) => matches!(
                error.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkDown
                    | ErrorKind::NotConnected
                    | ErrorKind::BrokenPipe
                    | ErrorKind::TimedOut
                    | ErrorKind::UnexpectedEof
            ),
            _ => false,
        }
    }
}
