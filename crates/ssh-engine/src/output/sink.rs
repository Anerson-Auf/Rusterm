use tokio_util::bytes::Bytes;

use crate::output::OutputError;

pub trait CommandOutputSink {
    async fn write_out(&mut self, bytes: &[u8]) -> Result<(), OutputError>;
    async fn write_err(&mut self, bytes: &[u8]) -> Result<(), OutputError>;
    async fn flush(&mut self) -> Result<(), OutputError>;
}
