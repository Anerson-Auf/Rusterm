use crate::output::{CommandOutputSink, OutputError};

const MAX_OUTPUT_SIZE: usize = 16 * 1024 * 1024;

pub struct BufferedSink {
    output: Vec<u8>,
    err: Vec<u8>,
    limit: usize,
}
impl Default for BufferedSink {
    fn default() -> Self {
        Self::new()
    }
}

impl BufferedSink {
    pub fn new() -> Self {
        Self::with_limit(MAX_OUTPUT_SIZE)
    }
    pub fn with_limit(limit: usize) -> Self {
        Self {
            output: Vec::new(),
            err: Vec::new(),
            limit,
        }
    }
    pub fn into_parts(self) -> (Vec<u8>, Vec<u8>) {
        (self.output, self.err)
    }
    fn can_append(&self, bytes: &[u8]) -> Result<(), OutputError> {
        if self.output.len() + self.err.len() + bytes.len() > self.limit {
            return Err(OutputError::LimitExceeded);
        }
        Ok(())
    }
}

impl CommandOutputSink for BufferedSink {
    async fn write_out(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
        self.can_append(bytes)?;
        self.output.extend_from_slice(bytes);
        Ok(())
    }
    async fn write_err(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
        self.can_append(bytes)?;
        self.err.extend_from_slice(bytes);
        Ok(())
    }
    async fn flush(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn writes_stdout() {
        let mut sink = BufferedSink::new();

        sink.write_out(b"hello").await.unwrap();

        let (stdout, stderr) = sink.into_parts();

        assert_eq!(stdout, b"hello");
        assert!(stderr.is_empty());
    }

    #[tokio::test]
    async fn writes_stderr() {
        let mut sink = BufferedSink::new();

        sink.write_err(b"error").await.unwrap();

        let (stdout, stderr) = sink.into_parts();

        assert!(stdout.is_empty());
        assert_eq!(stderr, b"error");
    }

    #[tokio::test]
    async fn separates_stdout_and_stderr() {
        let mut sink = BufferedSink::new();

        sink.write_out(b"output").await.unwrap();
        sink.write_err(b"error").await.unwrap();

        let (stdout, stderr) = sink.into_parts();

        assert_eq!(stdout, b"output");
        assert_eq!(stderr, b"error");
    }

    #[tokio::test]
    async fn preserves_chunk_order() {
        let mut sink = BufferedSink::new();

        sink.write_out(b"hello").await.unwrap();
        sink.write_out(b" ").await.unwrap();
        sink.write_out(b"world").await.unwrap();

        let (stdout, _) = sink.into_parts();

        assert_eq!(stdout, b"hello world");
    }

    #[tokio::test]
    async fn accepts_exact_limit() {
        let mut sink = BufferedSink::with_limit(8);

        sink.write_out(b"1234").await.unwrap();
        sink.write_err(b"5678").await.unwrap();

        let (stdout, stderr) = sink.into_parts();

        assert_eq!(stdout.len() + stderr.len(), 8);
    }

    #[tokio::test]
    async fn rejects_stdout_over_limit() {
        let mut sink = BufferedSink::with_limit(4);

        let result = sink.write_out(b"12345").await;

        assert!(matches!(result, Err(OutputError::LimitExceeded)));
    }

    #[tokio::test]
    async fn rejects_stderr_over_combined_limit() {
        let mut sink = BufferedSink::with_limit(8);

        sink.write_out(b"123456").await.unwrap();

        let result = sink.write_err(b"789").await;

        assert!(matches!(result, Err(OutputError::LimitExceeded)));
    }

    #[tokio::test]
    async fn preserves_data_after_limit_exceeded() {
        let mut sink = BufferedSink::with_limit(8);

        sink.write_out(b"1234").await.unwrap();
        sink.write_err(b"56").await.unwrap();

        let result = sink.write_out(b"789").await;

        assert!(matches!(result, Err(OutputError::LimitExceeded)));

        let (stdout, stderr) = sink.into_parts();

        assert_eq!(stdout, b"1234");
        assert_eq!(stderr, b"56");
    }

    #[tokio::test]
    async fn accepts_empty_chunks() {
        let mut sink = BufferedSink::with_limit(0);

        sink.write_out(b"").await.unwrap();
        sink.write_err(b"").await.unwrap();

        let (stdout, stderr) = sink.into_parts();

        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }

    #[tokio::test]
    async fn preserves_binary_data() {
        let mut sink = BufferedSink::new();

        let data = [0x00, 0xFF, 0x80, 0x01];

        sink.write_out(&data).await.unwrap();

        let (stdout, _) = sink.into_parts();

        assert_eq!(stdout, data);
    }

    #[tokio::test]
    async fn flush_preserves_buffered_data() {
        let mut sink = BufferedSink::new();

        sink.write_out(b"output").await.unwrap();
        sink.write_err(b"error").await.unwrap();

        sink.flush().await.unwrap();

        let (stdout, stderr) = sink.into_parts();

        assert_eq!(stdout, b"output");
        assert_eq!(stderr, b"error");
    }
}
