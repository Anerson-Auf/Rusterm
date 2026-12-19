use crate::auth::AuthMethod;
use tokio::time::Duration;

pub struct KeepAliveConfig {
    pub interval: Duration,
    pub max_attempts: usize,
}

pub struct Config<A = AuthMethod> {
    pub fingerprint: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub connect_timeout: Duration,
    pub auth_timeout: Duration,
    /// A one-shot closure defers moving credentials until the host key matches.
    pub auth: A,
    pub keep_alive_cfg: KeepAliveConfig,
}
