use crate::output::OutputError;

pub trait CommandOutputSink {
    fn write_out(&mut self, bytes: &[u8]) -> impl Future<Output = Result<(), OutputError>> + Send;
    fn write_err(&mut self, bytes: &[u8]) -> impl Future<Output = Result<(), OutputError>> + Send;
    fn flush(&mut self) -> impl Future<Output = Result<(), OutputError>> + Send;
}
