use rusterm_terminal::{Input, Size};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

const CAPACITY: usize = 2 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    Closed,
    Full,
}

const SAMPLES: usize = 256;

/// Input waiting for the session writer. Handing off a batch does not confirm delivery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputStats {
    pub pending_bytes: usize,
    pub peak_bytes: usize,
    pub discarded_bytes: usize,
    pub batches: u64,
    /// Time from the oldest write to handoff, over the last 256 batches.
    pub wait_p95_us: Option<u64>,
}

#[derive(Default)]
struct Pending {
    bytes: Vec<u8>,
    sent_resize: bool,
    closed: bool,
    first_write: Option<Instant>,
    peak: usize,
    discarded: usize,
    batches: u64,
    waits: Vec<u64>,
}

impl Pending {
    fn record(&mut self, micros: u64) {
        if self.waits.len() < SAMPLES {
            self.waits.push(micros);
        } else {
            self.waits[self.batches as usize % SAMPLES] = micros;
        }
        self.batches += 1;
    }

    fn take(&mut self) -> Option<Vec<u8>> {
        let start = self.first_write.take()?;
        self.sent_resize = false;
        self.record(start.elapsed().as_micros() as u64);
        Some(std::mem::take(&mut self.bytes))
    }
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    wake: Notify,
}

impl Queue {
    pub(super) fn close(&self) {
        let mut pending = self.pending.lock().unwrap();
        pending.closed = true;
        pending.first_write = None;
        pending.discarded += std::mem::take(&mut pending.bytes).len();
    }

    pub(super) fn stats(&self) -> InputStats {
        let pending = self.pending.lock().unwrap();
        let mut waits = pending.waits.clone();
        let mut stats = InputStats {
            pending_bytes: pending.bytes.len(),
            peak_bytes: pending.peak,
            discarded_bytes: pending.discarded,
            batches: pending.batches,
            wait_p95_us: None,
        };
        drop(pending);
        if !waits.is_empty() {
            let rank = (waits.len() * 95).div_ceil(100);
            stats.wait_p95_us = Some(*waits.select_nth_unstable(rank - 1).1);
        }
        stats
    }
}

pub(crate) struct InputSender {
    pub(super) queue: Arc<Queue>,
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
    // Never block the UI while holding a different terminal's queue.
    // A duplicate destination also fails the second try_lock.
    pub(super) fn enqueue_all(senders: &[&Self], line: &[u8]) -> Result<(), InputError> {
        if line.len() > CAPACITY || line.is_empty() {
            return Err(InputError::Full);
        }
        let mut guards = Vec::with_capacity(senders.len());
        for sender in senders {
            let pending = sender
                .queue
                .pending
                .try_lock()
                .map_err(|_| InputError::Full)?;
            if pending.closed || sender.stop.is_cancelled() {
                return Err(InputError::Closed);
            }
            if !pending.bytes.is_empty() {
                return Err(InputError::Full);
            }
            guards.push(pending);
        }
        let now = Instant::now();
        for pending in &mut guards {
            pending.first_write = Some(now);
            pending.bytes = line.to_vec();
            pending.peak = pending.peak.max(line.len());
        }
        drop(guards);
        for sender in senders {
            sender.queue.wake.notify_one();
        }
        Ok(())
    }

    pub fn write(&self, data: Vec<u8>) -> Result<(), InputError> {
        let mut pending = self.queue.pending.lock().unwrap();
        if pending.closed || self.stop.is_cancelled() {
            return Err(InputError::Closed);
        }
        if data.is_empty() {
            return Ok(());
        }
        if data.len() > CAPACITY - pending.bytes.len() {
            return Err(InputError::Full);
        }
        if pending.bytes.is_empty() {
            pending.first_write = Some(Instant::now());
            pending.bytes = data;
        } else {
            pending.bytes.extend_from_slice(&data);
        }
        pending.peak = pending.peak.max(pending.bytes.len());
        drop(pending);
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

impl Drop for InputReader {
    fn drop(&mut self) {
        self.queue.close();
    }
}

impl InputReader {
    pub fn initial_size(&mut self) -> Size {
        *self.size.borrow_and_update()
    }

    pub async fn next(&mut self) -> Option<Input> {
        loop {
            tokio::select! {
                biased;
                _=self.stop.cancelled()=>return None,
                _=self.queue.wake.notified()=>{}
                updated=self.size.changed()=>{
                    updated.ok()?;
                    if self.stop.is_cancelled(){return None;}
                    return Some(Input::Resize(self.initial_size()));
                }
            }
            let mut pending = self.queue.pending.lock().unwrap();
            if pending.closed || self.stop.is_cancelled() {
                return None;
            }
            if pending.bytes.is_empty() {
                continue;
            }
            // A redraw needs the new grid. Yield at most once per batch
            // so dragging the window cannot starve the queued keys.
            if !pending.sent_resize && self.size.has_changed().unwrap_or(false) {
                pending.sent_resize = true;
                self.queue.wake.notify_one();
                return Some(Input::Resize(*self.size.borrow_and_update()));
            }
            return pending.take().map(Input::Data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn group_input_rejects_busy_repeated_or_closed_queues_before_writing() {
        let (a, mut rx) = channel(CancellationToken::new(), Size::default());
        let (b, mut ry) = channel(CancellationToken::new(), Size::default());
        let group = &[&a, &b];
        let line = b"status\r";
        assert!(InputSender::enqueue_all(&[&a, &a], line).is_err());
        b.write(vec![b'x']).unwrap();
        assert!(InputSender::enqueue_all(group, line).is_err());
        assert_eq!(a.queue.stats().pending_bytes, 0);
        assert!(matches!(ry.next().await, Some(Input::Data(bytes)) if bytes == b"x"));
        InputSender::enqueue_all(group, line).unwrap();
        assert!(matches!(rx.next().await, Some(Input::Data(bytes)) if bytes == line));
        assert!(matches!(ry.next().await, Some(Input::Data(bytes)) if bytes == line));
        drop(ry);
        assert_eq!(
            InputSender::enqueue_all(group, line),
            Err(InputError::Closed)
        );
        assert_eq!(a.queue.stats().pending_bytes, 0);
    }

    #[test]
    fn closing_during_a_write_never_leaves_pending_input() {
        let (tx, rx) = channel(CancellationToken::new(), Size::default());
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                start.wait();
                tx.write(vec![1; 1024])
            });
            start.wait();
            drop(rx);
            let accepted = match writer.join().unwrap() {
                Ok(()) => 1024,
                Err(InputError::Closed) => 0,
                Err(InputError::Full) => panic!("a single write fits"),
            };
            let stats = tx.queue.stats();
            assert_eq!(stats.discarded_bytes, accepted);
            assert_eq!(stats.pending_bytes, 0);
        });
    }

    #[tokio::test]
    async fn disconnected_tab_releases_pending_input() {
        let stop = CancellationToken::new();
        let (tx, mut rx) = channel(stop.clone(), Size::default());
        tx.write(vec![1; CAPACITY]).unwrap();
        stop.cancel();
        assert!(rx.next().await.is_none());
        drop(rx);
        assert_eq!(tx.queue.pending.lock().unwrap().bytes.capacity(), 0);
        assert_eq!(tx.queue.stats().discarded_bytes, CAPACITY);
        assert_eq!(tx.write(vec![1]), Err(InputError::Closed));
    }

    #[test]
    fn dropping_the_only_reader_rejects_late_writes_without_cancelling_the_session() {
        let stop = CancellationToken::new();
        let (tx, rx) = channel(stop.clone(), Size::default());
        tx.write(vec![7; 8]).unwrap();
        drop(rx);
        assert!(!stop.is_cancelled());
        assert_eq!(tx.write(vec![2]), Err(InputError::Closed));
        tx.queue.close();
        assert_eq!(
            tx.queue.stats(),
            InputStats {
                peak_bytes: 8,
                discarded_bytes: 8,
                ..Default::default()
            }
        );
    }

    #[test]
    fn wait_percentile_uses_the_most_recent_batches() {
        let queue = Queue::default();
        assert_eq!(queue.stats().wait_p95_us, None);
        for n in 1..=20 {
            queue.pending.lock().unwrap().record(n);
        }
        assert_eq!(queue.stats().wait_p95_us, Some(19));
        for _ in 0..SAMPLES {
            queue.pending.lock().unwrap().record(3);
        }
        assert_eq!(queue.stats().wait_p95_us, Some(3));
        assert_eq!(queue.pending.lock().unwrap().waits.len(), SAMPLES);
    }

    #[tokio::test]
    async fn resize_reaches_the_terminal_before_a_queued_redraw() {
        let (tx, mut rx) = channel(CancellationToken::new(), Size::default());
        for cols in 80..112 {
            let size = Size { cols, rows: 24 };
            tx.resize(size);
            tx.write(vec![0x0c]).unwrap();
            assert!(matches!(rx.next().await, Some(Input::Resize(s)) if s == size));
            assert_eq!(tx.queue.stats().pending_bytes, 1);
            assert!(matches!(rx.next().await, Some(Input::Data(bytes)) if bytes == [0x0c]));
        }
        assert_eq!(tx.queue.stats().batches, 32);
    }

    #[tokio::test]
    async fn repeated_resize_does_not_starve_a_waiting_key() {
        let (tx, mut rx) = channel(CancellationToken::new(), Size::default());
        tx.resize(Size { cols: 82, rows: 24 });
        tx.write(vec![b'G']).unwrap();
        assert!(matches!(rx.next().await, Some(Input::Resize(_))));
        let latest = Size { cols: 81, rows: 23 };
        tx.resize(latest);
        assert!(matches!(rx.next().await, Some(Input::Data(bytes)) if bytes == b"G"));
        assert!(matches!(rx.next().await, Some(Input::Resize(s)) if s == latest));
    }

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
        let stats = tx.queue.stats();
        assert_eq!(stats.peak_bytes, expected.len());
        assert_eq!(stats.pending_bytes, 0);
        assert_eq!(stats.batches, 1);
        assert!(stats.wait_p95_us.is_some());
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
