use rusterm_ssh_engine::SshError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisconnectReason {
    User,
    ShellExited,
    TransportLost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    Connect,
    Timeout,
    HostKeyChanged,
    Authentication,
    PrivateKey,
    Shell,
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
            Some(SshError::HostKeyChanged { .. }) => Failure::HostKeyChanged,
            Some(SshError::AuthenticationRejected | SshError::AuthenticationFailed(_)) => {
                Failure::Authentication
            }
            Some(SshError::PrivateKeyLoadFailed(_) | SshError::KeyReaderStopped) => {
                Failure::PrivateKey
            }
            Some(
                SshError::ConnectionTimeout
                | SshError::AuthenticationTimeout
                | SshError::ChannelOpenTimeout,
            ) => Failure::Timeout,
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
        matches!(self, Self::Disconnected(_) | Self::Failed(_))
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connecting => "Подключение",
            Self::VerifyingHost => "Проверка ключа",
            Self::Authenticating => "Аутентификация",
            Self::OpeningShell => "Запуск терминала",
            Self::Ready => "Подключён",
            Self::Disconnecting => "Завершение сеанса",
            Self::Disconnected(DisconnectReason::User) => "Отключён",
            Self::Disconnected(DisconnectReason::ShellExited) => "Сеанс завершён",
            Self::Disconnected(DisconnectReason::TransportLost) => "Связь потеряна",
            Self::Failed(_) => "Ошибка",
        }
    }

    pub fn message(&self) -> Option<&'static str> {
        match self {
            Self::Disconnected(DisconnectReason::TransportLost) => {
                Some("Связь с сервером потеряна. При подключении откроется новый shell.")
            }
            Self::Failed(error) => Some(match error.kind {
                Failure::Connect => "Не удалось подключиться. Проверь адрес, порт и соединение.",
                Failure::Timeout => "Время ожидания истекло. Проверь доступность сервера.",
                Failure::HostKeyChanged => {
                    "Ключ сервера изменился. Вход заблокирован. Сверь отпечатки с администратором."
                }
                Failure::Authentication => {
                    "Сервер отклонил вход. Проверь логин и способ аутентификации."
                }
                Failure::PrivateKey => "Не удалось открыть ключ. Проверь путь и парольную фразу.",
                Failure::Shell => "Сервер не открыл терминал. Проверь разрешения на PTY.",
                Failure::Local => "Ошибка локального терминала. Проверь доступность оболочки.",
                Failure::InputOverflow => {
                    "Сервер не успевает принимать ввод. Сеанс остановлен, чтобы избежать выполнения неполной команды."
                }
                Failure::Worker => "Сеанс неожиданно остановлен.",
            }),
            _ => None,
        }
    }
}
