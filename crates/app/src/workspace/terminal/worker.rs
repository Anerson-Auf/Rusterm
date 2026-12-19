use super::{Event, GridSize, Screen};
use rusterm_terminal::{Run, TerminalColors};
use std::sync::{Arc, Mutex};
use tokio_util::bytes::Bytes;

#[cfg(test)]
mod tests;

const BATCH_BYTES: usize = 64 * 1024;
const BATCH_PACKETS: usize = 32;

// Keep the first control event in order, even if a disconnect is already queued.
pub(in crate::workspace) fn output_batch(
    first: Bytes,
    mut next: impl FnMut() -> Option<Event>,
    pending: &mut Option<Event>,
) -> Vec<Bytes> {
    let mut budget = BATCH_BYTES;
    let mut packets = Vec::new();
    let mut bytes = first;
    loop {
        if bytes.len() > budget {
            *pending = Some(Event::Output(bytes.split_off(budget)));
        }
        budget -= bytes.len();
        packets.push(bytes);
        if budget == 0 || packets.len() == BATCH_PACKETS {
            break;
        }
        match next() {
            Some(Event::Output(data)) => bytes = data,
            other => {
                *pending = other;
                break;
            }
        }
    }
    packets
}

#[derive(Clone)]
pub(in crate::workspace) struct Worker(Arc<Mutex<State>>);

struct State {
    screen: Screen,
    focused: bool,
    rows: Vec<Option<Vec<Run>>>,
}

impl State {
    fn prepare(&mut self, force: bool) {
        self.rows
            .resize_with(self.screen.size().rows.into(), || None);
        self.screen.update_rows(self.focused, force, |i, runs| {
            self.rows[i] = Some(runs);
        });
    }
}

impl Worker {
    // A synchronized frame may end without another output packet. Preserve any
    // pending event so the same session always consumes the frame before EOF.
    pub(in crate::workspace) async fn update_due(
        deadline: std::time::Instant,
        events: &rusterm_session::SessionEvents,
        pending: &mut Option<Event>,
        executor: &gpui_kit::BackgroundExecutor,
    ) -> bool {
        let delay = deadline.saturating_duration_since(std::time::Instant::now());
        if delay.is_zero() {
            return true;
        }
        if pending.is_none() {
            *pending = tokio::select! {
                biased;
                _ = executor.timer(delay) => return true,
                event = events.recv() => event.ok(),
            };
        }
        match pending {
            None => true,
            Some(Event::State(state)) => state.closed(),
            _ => false,
        }
    }

    pub(in crate::workspace) fn finish_update(&self, visible: bool) -> Vec<u8> {
        let mut state = self.0.lock().unwrap();
        let reply = state.screen.finish_update();
        if visible {
            state.prepare(false);
        }
        reply
    }

    pub(in crate::workspace) fn new(screen: Screen) -> Self {
        Self(Arc::new(Mutex::new(State {
            screen,
            focused: true,
            rows: Vec::new(),
        })))
    }

    pub(in crate::workspace) fn with<R>(&self, edit: impl FnOnce(&mut Screen) -> R) -> R {
        edit(&mut self.0.lock().unwrap().screen)
    }

    pub(in crate::workspace) fn size(&self) -> GridSize {
        self.with(|s| s.size())
    }

    pub(in crate::workspace) fn colors(&self) -> TerminalColors {
        self.with(|s| s.colors())
    }

    pub(super) fn selected(&self) -> Option<String> {
        self.with(|s| s.selected())
    }

    pub(in crate::workspace) fn paste(&self, text: &str) -> Vec<u8> {
        self.with(|screen| {
            screen.bottom();
            screen.paste(text)
        })
    }

    // One foreground consumer awaits each batch before submitting the next.
    // Yield the grid between slices so a long paste echo cannot monopolize input.
    pub(in crate::workspace) fn parse(&self, packets: Vec<Bytes>, visible: bool) -> Vec<u8> {
        let mut reply = Vec::new();
        for packet in packets {
            for slice in packet.chunks(4096) {
                let bytes = self.with(|screen| screen.feed(slice));
                if reply.is_empty() {
                    reply = bytes;
                } else {
                    reply.extend(bytes);
                }
            }
        }
        if visible {
            self.0.lock().unwrap().prepare(false);
        }
        reply
    }

    // More than one batch can arrive before paint. Retain the newest value
    // of each damaged row, including empty rows which erase old text.
    pub(super) fn snapshot(&self, focused: bool, reset: bool) -> Vec<(usize, Vec<Run>)> {
        let mut state = self.0.lock().unwrap();
        state.focused = focused;
        state.prepare(reset);
        state
            .rows
            .iter_mut()
            .enumerate()
            .filter_map(|(i, row)| row.take().map(|runs| (i, runs)))
            .collect()
    }

    #[cfg(test)]
    pub(in crate::workspace) fn feed(&self, bytes: &[u8]) -> Vec<u8> {
        self.with(|screen| screen.feed(bytes))
    }

    #[cfg(test)]
    pub(in crate::workspace) fn runs(&self, focused: bool) -> Vec<Run> {
        self.with(|screen| screen.runs(focused))
    }
}
