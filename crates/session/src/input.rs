use rusterm_terminal::{Input, Size};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

const CAPACITY: usize = 2 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    Closed,
    Full,
}

#[derive(Default)]
struct Queue {
    bytes: Mutex<Vec<u8>>,
    wake: Notify,
}

pub(crate) struct InputSender {
    queue: Arc<Queue>,
    size: watch::Sender<Size>,
    stop: CancellationToken,
}

pub(crate) struct InputReader {
    queue: Arc<Queue>,
    size: watch::Receiver<Size>,
    stop: CancellationToken,
}

pub(crate) fn channel(stop: CancellationToken, size: Size) -> (InputSender, InputReader) {
    let (tx, rx) = watch::channel(size);
    let queue = Arc::new(Queue::default());
    (
        InputSender {
            queue: queue.clone(),
            size: tx,
            stop: stop.clone(),
        },
        InputReader {
            queue,
            size: rx,
            stop,
        },
    )
}

impl InputSender {
    pub fn write(&self, data: Vec<u8>) -> Result<(), InputError> {
        if self.stop.is_cancelled() {
            return Err(InputError::Closed);
        }
        if data.is_empty() {
            return Ok(());
        }
        let mut bytes = self.queue.bytes.lock().unwrap();
        if data.len() > CAPACITY - bytes.len() {
            return Err(InputError::Full);
        }
        if bytes.is_empty() {
            *bytes = data;
        } else {
            bytes.extend_from_slice(&data);
        }
        drop(bytes);
        self.queue.wake.notify_one();
        Ok(())
    }

    pub fn resize(&self, size: Size) {
        self.size.send_if_modified(|old| {
            if *old == size {
                return false;
            }
            *old = size;
            true
        });
    }
}

impl InputReader {
    pub fn initial_size(&mut self) -> Size {
        *self.size.borrow_and_update()
    }

    pub async fn next(&mut self) -> Option<Input> {
        loop {
            tokio::select! {
                _=self.stop.cancelled()=>return None,
                updated=self.size.changed()=>{
                    updated.ok()?;
                    if self.stop.is_cancelled(){return None;}
                    return Some(Input::Resize(self.initial_size()));
                }
                _=self.queue.wake.notified()=>{
                    if self.stop.is_cancelled(){return None;}
                    let bytes=std::mem::take(&mut *self.queue.bytes.lock().unwrap());
                    if !bytes.is_empty(){return Some(Input::Data(bytes));}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn burst_preserves_fifo_and_coalesces_resize() {
        let (tx, mut rx) = channel(CancellationToken::new(), Size::default());
        let mut expected = Vec::new();
        for n in 1..=4096u16 {
            let bytes = n.to_le_bytes().to_vec();
            expected.extend_from_slice(&bytes);
            tx.write(bytes).unwrap();
            tx.resize(Size { cols: n, rows: 30 });
        }
        let mut bytes = Vec::new();
        let mut cols = 0;
        for _ in 0..2 {
            match rx.next().await.unwrap() {
                Input::Resize(size) => cols = size.cols,
                Input::Data(chunk) => bytes.extend(chunk),
            }
        }
        assert_eq!(cols, 4096);
        assert_eq!(bytes, expected);
    }
    #[tokio::test]
    async fn overflow_is_atomic_and_cancellation_discards_pending_input() {
        let stop = CancellationToken::new();
        let (tx, mut rx) = channel(stop.clone(), Size::default());
        tx.write(vec![1; CAPACITY]).unwrap();
        assert_eq!(tx.write(vec![2]), Err(InputError::Full));
        assert!(matches!(rx.next().await,Some(Input::Data(v)) if v.len()==CAPACITY));
        tx.write(b"old".to_vec()).unwrap();
        stop.cancel();
        assert!(rx.next().await.is_none());
        assert_eq!(tx.write(vec![1]), Err(InputError::Closed));
    }
}
