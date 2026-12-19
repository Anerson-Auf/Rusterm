use rusterm_i18n as tr;
use rusterm_ssh_engine::SshError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisconnectReason {
    User,
    HostKeyReplaced,
    ShellExited,
    TmuxFailed,
    TransportLost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    Connect,
    Jump,
    Proxy,
    Timeout,
    HostKeyChanged,
    Authentication,
    InvalidChallenge,
    PrivateKey,
    Certificate,
    SavedPassword,
    AgentUnavailable,
    AgentKeyMissing,
    AgentSigningFailed,
    Shell,
    Sftp,
    Tmux,
    Serial,
    Local,
    InputOverflow,
    Worker,
}

#[derive(Clone, Debug)]
pub struct HostKeyChange {
    pub(crate) expected: String,
    pub(crate) actual: String,
}

impl HostKeyChange {
    pub fn expected(&self) -> &str {
        &self.expected
    }
    pub fn matches(&self, verified: &str) -> bool {
        self.expected != self.actual
            && self.actual == verified
            && verified.strip_prefix("SHA256:").is_some_and(|s| {
                s.len() == 43
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
            })
    }
}

#[derive(Debug)]
pub struct SessionError {
    pub host_keys: Option<HostKeyChange>,
    pub kind: Failure,
    pub detail: String,
}

impl SessionError {
    pub fn from_error(error: anyhow::Error, local: bool) -> Self {
        let mut host_keys = None;
        let kind = match error.downcast_ref::<SshError>() {
            Some(SshError::ProxyFailed) => Failure::Proxy,
            Some(SshError::JumpClosed | SshError::JumpFailed(_)) => Failure::Jump,
            Some(SshError::HostKeyChanged { expected, actual }) => {
                host_keys = Some(HostKeyChange {
                    expected: expected.clone(),
                    actual: actual.clone(),
                });
                Failure::HostKeyChanged
            }
            Some(SshError::AuthenticationRejected | SshError::AuthenticationFailed(_)) => {
                Failure::Authentication
            }
            Some(SshError::InvalidChallenge) => Failure::InvalidChallenge,
            Some(SshError::PasswordUnavailable) => Failure::SavedPassword,
            Some(SshError::AgentUnavailable) => Failure::AgentUnavailable,
            Some(SshError::AgentKeyMissing) => Failure::AgentKeyMissing,
            Some(SshError::AgentSigningFailed) => Failure::AgentSigningFailed,
            Some(SshError::CertificateInvalid) => Failure::Certificate,
            Some(SshError::PrivateKeyLoadFailed(_) | SshError::KeyReaderStopped) => {
                Failure::PrivateKey
            }
            Some(
                SshError::ConnectionTimeout
                | SshError::AuthenticationTimeout
                | SshError::ChannelOpenTimeout,
            ) => Failure::Timeout,
            Some(SshError::RequestRejected("sftp")) => Failure::Sftp,
            Some(SshError::RequestRejected("tmux")) => Failure::Tmux,
            Some(
                SshError::RequestRejected(_)
                | SshError::ChannelOpenFailed(_)
                | SshError::Channel(_),
            ) => Failure::Shell,
            _ if local => Failure::Local,
            _ => Failure::Connect,
        };
        Self {
            kind,
            host_keys,
            detail: format!("{error:#}"),
        }
    }
}

#[derive(Debug)]
pub enum SessionState {
    Restored,
    Connecting,
    VerifyingHost,
    Authenticating,
    OpeningShell,
    OpeningSftp,
    Ready,
    Disconnecting,
    Disconnected(DisconnectReason),
    Failed(SessionError),
}

impl SessionState {
    pub fn ready(&self) -> bool {
        matches!(self, Self::Ready)
    }
    pub fn closed(&self) -> bool {
        matches!(
            self,
            Self::Restored | Self::Disconnected(_) | Self::Failed(_)
        )
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Restored => tr::inactive(),
            Self::Connecting => tr::connecting(),
            Self::VerifyingHost => tr::verifying_host(),
            Self::Authenticating => tr::authenticating(),
            Self::OpeningShell => tr::opening_shell(),
            Self::OpeningSftp => tr::opening_sftp(),
            Self::Ready => tr::ready(),
            Self::Disconnecting => tr::disconnecting(),
            Self::Disconnected(DisconnectReason::User | DisconnectReason::HostKeyReplaced) => {
                tr::disconnected()
            }
            Self::Disconnected(DisconnectReason::ShellExited) => tr::exited(),
            Self::Disconnected(DisconnectReason::TmuxFailed) => tr::error(),
            Self::Disconnected(DisconnectReason::TransportLost) => tr::connection_lost(),
            Self::Failed(_) => tr::error(),
        }
    }

    pub fn message(&self) -> Option<&'static str> {
        match self {
            Self::Disconnected(DisconnectReason::TransportLost) => Some(tr::lost_detail()),
            Self::Disconnected(DisconnectReason::TmuxFailed) => Some(tr::tmux_failed()),
            Self::Failed(error) => Some(match error.kind {
                Failure::Connect => tr::connect_error(),
                Failure::Proxy => tr::proxy_failed(),
                Failure::Jump => tr::jump_failed(),
                Failure::Timeout => tr::timeout(),
                Failure::HostKeyChanged => tr::host_key_changed(),
                Failure::Authentication => tr::auth_error(),
                Failure::Certificate => tr::certificate_error(),
                Failure::PrivateKey => tr::key_error(),
                Failure::InvalidChallenge => tr::invalid_challenge(),
                Failure::SavedPassword => tr::password_unavailable(),
                Failure::AgentUnavailable => tr::agent_unavailable(),
                Failure::AgentKeyMissing => tr::agent_missing(),
                Failure::AgentSigningFailed => tr::agent_declined(),
                Failure::Shell => tr::shell_error(),
                Failure::Sftp => tr::sftp_unavailable(),
                Failure::Tmux => tr::tmux_failed(),
                Failure::Serial => tr::serial_error(),
                Failure::Local => tr::local_error(),
                Failure::InputOverflow => tr::input_overflow(),
                Failure::Worker => tr::worker_error(),
            }),
            _ => None,
        }
    }
}
