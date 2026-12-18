use std::path::Path;

use tokio::{
    fs::File,
    io::{AsyncWriteExt, BufWriter},
};

use crate::output::{CommandOutputSink, OutputError};
pub struct FileSink {
    fileout: BufWriter<File>,
    fileerr: BufWriter<File>,
}
impl FileSink {
    pub async fn new(
        path_out: impl AsRef<Path>,
        path_err: impl AsRef<Path>,
    ) -> Result<Self, OutputError> {
        Ok(Self {
            fileout: BufWriter::new(File::create(path_out).await.map_err(OutputError::IOError)?),
            fileerr: BufWriter::new(File::create(path_err).await.map_err(OutputError::IOError)?),
        })
    }
}

impl CommandOutputSink for FileSink {
    async fn write_out(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
        self.fileout
            .write_all(bytes)
            .await
            .map_err(OutputError::IOError)
    }
    async fn write_err(&mut self, bytes: &[u8]) -> Result<(), OutputError> {
        self.fileerr
            .write_all(bytes)
            .await
            .map_err(OutputError::IOError)
    }
    async fn flush(&mut self) -> Result<(), OutputError> {
        self.fileout.flush().await.map_err(OutputError::IOError)?;
        self.fileerr.flush().await.map_err(OutputError::IOError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use tokio::fs;

    #[tokio::test]
    async fn writes_stdout_to_file() {
        let dir = tempdir().unwrap();
        let out = dir.path().join("out.txt");
        let err = dir.path().join("err.txt");

        let mut sink = FileSink::new(&out, &err).await.unwrap();

        sink.write_out(b"hello world").await.unwrap();
        sink.flush().await.unwrap();

        assert_eq!(fs::read(&out).await.unwrap(), b"hello world");
        assert!(fs::read(&err).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn writes_stderr_to_file() {
        let dir = tempdir().unwrap();
        let out = dir.path().join("out.txt");
        let err = dir.path().join("err.txt");

        let mut sink = FileSink::new(&out, &err).await.unwrap();

        sink.write_err(b"error").await.unwrap();
        sink.flush().await.unwrap();

        assert_eq!(fs::read(&err).await.unwrap(), b"error");
        assert!(fs::read(&out).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn preserves_chunk_order() {
        let dir = tempdir().unwrap();
        let out = dir.path().join("out.txt");
        let err = dir.path().join("err.txt");

        let mut sink = FileSink::new(&out, &err).await.unwrap();

        sink.write_out(b"first").await.unwrap();
        sink.write_out(b" second").await.unwrap();
        sink.write_out(b" third").await.unwrap();

        sink.flush().await.unwrap();

        assert_eq!(fs::read(&out).await.unwrap(), b"first second third");
    }

    #[tokio::test]
    async fn flushes_both_streams() {
        let dir = tempdir().unwrap();
        let out = dir.path().join("out.txt");
        let err = dir.path().join("err.txt");

        let mut sink = FileSink::new(&out, &err).await.unwrap();

        sink.write_out(b"output").await.unwrap();
        sink.write_err(b"error").await.unwrap();

        sink.flush().await.unwrap();

        assert_eq!(fs::read(&out).await.unwrap(), b"output");
        assert_eq!(fs::read(&err).await.unwrap(), b"error");
    }

    #[tokio::test]
    async fn preserves_binary_data() {
        let dir = tempdir().unwrap();
        let out = dir.path().join("out.bin");
        let err = dir.path().join("err.bin");

        let mut sink = FileSink::new(&out, &err).await.unwrap();

        let data = [0x00, 0xFF, 0x80, 0x01];

        sink.write_out(&data).await.unwrap();
        sink.flush().await.unwrap();

        assert_eq!(fs::read(&out).await.unwrap(), data);
    }

    #[tokio::test]
    async fn rejects_invalid_file_path() {
        let dir = tempdir().unwrap();

        let out = dir.path().join("missing").join("out.txt");
        let err = dir.path().join("err.txt");

        let result = FileSink::new(&out, &err).await;

        assert!(matches!(result, Err(OutputError::IOError(_))));
    }
}
