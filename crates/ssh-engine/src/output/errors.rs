use thiserror::Error;
use tokio::io;

#[derive(Debug, Error)]
pub enum OutputError {
    #[error("IO error: {0}")]
    IOError(#[source] io::Error),

    #[error("Output limit exceeded")]
    LimitExceeded,

    #[error("Flush timeout")]
    FlushTimeout,
}
