use rusterm_i18n as tr;
use rusterm_ssh_engine::SshError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisconnectReason {
    User,
    ShellExited,
    TmuxFailed,
    TransportLost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    Connect,
    Jump,
    Timeout,
    HostKeyChanged,
    Authentication,
    InvalidChallenge,
    PrivateKey,
    SavedPassword,
    AgentUnavailable,
    AgentKeyMissing,
    AgentSigningFailed,
    Shell,
    Tmux,
    Local,
    InputOverflow,
    Worker,
}

#[derive(Debug)]
pub struct SessionError {
    pub kind: Failure,
    pub detail: String,
}

impl SessionError {
    pub fn from_error(error: anyhow::Error, local: bool) -> Self {
        let kind = match error.downcast_ref::<SshError>() {
            Some(SshError::JumpClosed | SshError::JumpFailed(_)) => Failure::Jump,
            Some(SshError::HostKeyChanged { .. }) => Failure::HostKeyChanged,
            Some(SshError::AuthenticationRejected | SshError::AuthenticationFailed(_)) => {
                Failure::Authentication
            }
            Some(SshError::InvalidChallenge) => Failure::InvalidChallenge,
            Some(SshError::PasswordUnavailable) => Failure::SavedPassword,
            Some(SshError::AgentUnavailable) => Failure::AgentUnavailable,
            Some(SshError::AgentKeyMissing) => Failure::AgentKeyMissing,
            Some(SshError::AgentSigningFailed) => Failure::AgentSigningFailed,
            Some(SshError::PrivateKeyLoadFailed(_) | SshError::KeyReaderStopped) => {
                Failure::PrivateKey
            }
            Some(
                SshError::ConnectionTimeout
                | SshError::AuthenticationTimeout
                | SshError::ChannelOpenTimeout,
            ) => Failure::Timeout,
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
            Self::Ready => tr::ready(),
            Self::Disconnecting => tr::disconnecting(),
            Self::Disconnected(DisconnectReason::User) => tr::disconnected(),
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
                Failure::Jump => tr::jump_failed(),
                Failure::Timeout => tr::timeout(),
                Failure::HostKeyChanged => tr::host_key_changed(),
                Failure::Authentication => tr::auth_error(),
                Failure::PrivateKey => tr::key_error(),
                Failure::InvalidChallenge => tr::invalid_challenge(),
                Failure::SavedPassword => tr::password_unavailable(),
                Failure::AgentUnavailable => tr::agent_unavailable(),
                Failure::AgentKeyMissing => tr::agent_missing(),
                Failure::AgentSigningFailed => tr::agent_declined(),
                Failure::Shell => tr::shell_error(),
                Failure::Tmux => tr::tmux_failed(),
                Failure::Local => tr::local_error(),
                Failure::InputOverflow => tr::input_overflow(),
                Failure::Worker => tr::worker_error(),
            }),
            _ => None,
        }
    }
}
