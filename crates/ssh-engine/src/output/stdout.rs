use tokio::io::AsyncWriteExt;
use tokio::io::{self, Stderr, Stdout};

use crate::output::{CommandOutputSink, OutputError};
pub struct StdOutputSink {
    stdout: Stdout,
    stderr: Stderr,
}
impl Default for StdOutputSink {
    fn default() -> Self {
        Self::new()
    }
}

impl StdOutputSink {
    pub fn new() -> Self {
        Self {
            stdout: io::stdout(),
            stderr: io::stderr(),
        }
    }
}

impl CommandOutputSink for StdOutputSink {
    async fn write_out(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
        self.stdout
            .write_all(bytes)
            .await
            .map_err(OutputError::IOError)
    }
    async fn write_err(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
        self.stderr
            .write_all(bytes)
            .await
            .map_err(OutputError::IOError)
    }
    async fn flush(&mut self) -> Result<(), OutputError> {
        self.stdout.flush().await.map_err(OutputError::IOError)?;
        self.stderr.flush().await.map_err(OutputError::IOError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn writes_stdout() {
        let mut sink = StdOutputSink::new();

        sink.write_out(b"[TEST] stdout\n").await.unwrap();
        sink.flush().await.unwrap();
    }

    #[tokio::test]
    async fn writes_stderr() {
        let mut sink = StdOutputSink::new();

        sink.write_err(b"[TEST] stderr\n").await.unwrap();
        sink.flush().await.unwrap();
    }

    #[tokio::test]
    async fn flushes_empty_streams() {
        let mut sink = StdOutputSink::new();

        sink.flush().await.unwrap();
    }
}
