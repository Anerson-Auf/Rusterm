use super::{Event, SessionState};
use async_channel::{Receiver, RecvError, Sender, TryRecvError, bounded};

/// A session always drains its accepted output before reporting why it ended.
pub struct SessionEvents {
    pending: Receiver<Event>,
    completion: Receiver<SessionState>,
}

impl SessionEvents {
    pub(super) fn channel() -> (Sender<Event>, impl FnOnce(SessionState), Self) {
        let (tx, pending) = bounded(64);
        let (finish, completion) = bounded(1);
        let stream = tx.clone();
        let complete = move |state| {
            // Reserve the last state independently of the UI's read rate. Closing
            // also wakes a blocked PTY reader that still holds a sender.
            let _ = finish.try_send(state);
            stream.close();
            drop(finish);
        };
        (
            tx,
            complete,
            Self {
                pending,
                completion,
            },
        )
    }

    pub async fn recv(&self) -> Result<Event, RecvError> {
        match self.pending.recv().await {
            Ok(event) => Ok(event),
            Err(_) => self.completion.recv().await.map(Event::State),
        }
    }

    pub fn try_recv(&self) -> Result<Event, TryRecvError> {
        match self.pending.try_recv() {
            Err(TryRecvError::Closed) => self.completion.try_recv().map(Event::State),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DisconnectReason;

    #[tokio::test]
    async fn full_queue_keeps_output_and_reports_disconnect_once() {
        let (tx, finish, events) = SessionEvents::channel();
        let capacity = tx.capacity().unwrap();
        for index in 0..capacity {
            tx.try_send(Event::Progress(crate::Progress::Running {
                done: index as u64,
                total: capacity as u64,
                bytes_per_second: None,
            }))
            .unwrap();
        }
        assert!(tx.is_full());
        finish(SessionState::Disconnected(DisconnectReason::TransportLost));
        assert!(tx.is_closed());
        for index in 0..capacity {
            assert!(
                matches!(events.try_recv(), Ok(Event::Progress(crate::Progress::Running{done,..})) if done == index as u64)
            );
        }
        assert!(matches!(
            events.recv().await,
            Ok(Event::State(SessionState::Disconnected(
                DisconnectReason::TransportLost
            )))
        ));
        assert!(matches!(events.try_recv(), Err(TryRecvError::Closed)));
    }

    #[tokio::test]
    async fn a_batch_can_drain_the_last_event_without_an_extra_wakeup() {
        let (tx, finish, events) = SessionEvents::channel();
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
        tx.send(Event::State(SessionState::Ready)).await.unwrap();
        finish(SessionState::Disconnected(DisconnectReason::User));
        assert!(matches!(
            events.recv().await,
            Ok(Event::State(SessionState::Ready))
        ));
        assert!(matches!(
            events.try_recv(),
            Ok(Event::State(SessionState::Disconnected(
                DisconnectReason::User
            )))
        ));
        assert!(events.recv().await.is_err());
    }
}
