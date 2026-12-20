use tokio::io::{AsyncWrite, BufWriter};
use tokio_util::either::Either;

const BATCH: usize = 128 * 1024;

// Each write to a Tokio file schedules work on the blocking pool. The copy
// loop flushes this buffer before pausing and before reporting completion.
pub(super) fn download<W: AsyncWrite>(file: W, remaining: u64) -> Either<W, BufWriter<W>> {
    if remaining < BATCH as u64 {
        Either::Left(file)
    } else {
        Either::Right(BufWriter::with_capacity(BATCH, file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn two_blocks_reach_the_file_together_and_the_tail_survives_flush() {
        let block = vec![17; BATCH / 2];
        let mut file = vec![3; 7];
        let Either::Right(mut writer) = download(&mut file, BATCH as u64 + 1) else {
            panic!("expected a buffered download");
        };
        writer.write_all(&block).await.unwrap();
        writer.write_all(&block).await.unwrap();
        assert_eq!(writer.get_ref().len(), 7);
        writer.write_all(&[19]).await.unwrap();
        assert_eq!(writer.get_ref().len(), 7 + BATCH);
        writer.flush().await.unwrap();
        assert_eq!(&file[..7], &[3; 7]);
        assert_eq!(&file[7..], [block.as_slice(), &block, &[19]].concat());
        assert!(matches!(download(&mut file, 1), Either::Left(_)));
    }

    #[tokio::test]
    async fn a_failed_final_write_fails_the_download() {
        let (file, reader) = tokio::io::duplex(1);
        drop(reader);
        let data = vec![42; BATCH];
        let result = crate::transfer(
            &data[..],
            download(file, BATCH as u64),
            0..BATCH as u64,
            &CancellationToken::new(),
            |_, _| {},
            || async { Ok(()) },
        )
        .await;
        assert_eq!(
            result
                .unwrap_err()
                .downcast::<std::io::Error>()
                .unwrap()
                .kind(),
            std::io::ErrorKind::BrokenPipe
        );
    }
}
