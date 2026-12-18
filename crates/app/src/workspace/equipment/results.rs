use super::{Device, Equipment, Status, equipment, tr};
use gpui_kit::{UniformListScrollHandle, point, px};
use std::time::{Instant, SystemTime};

pub(super) const ROW_HEIGHT: f32 = 32.;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Waiting,
    Offline,
    Issues,
    Checked,
}

impl Filter {
    pub fn choices() -> [(Self, &'static str, &'static str); 5] {
        [
            (Self::All, "devices-all", tr::filter_all()),
            (Self::Waiting, "devices-waiting", tr::filter_waiting()),
            (Self::Offline, "devices-offline", tr::filter_offline()),
            (Self::Issues, "devices-issues", tr::filter_issues()),
            (Self::Checked, "devices-checked", tr::filter_checked()),
        ]
    }

    fn includes(self, status: Status) -> bool {
        self == Self::All
            || self
                == match status {
                    Status::Connecting | Status::Executing(_) | Status::Pending => Self::Waiting,
                    Status::Checked => Self::Checked,
                    Status::Offline => Self::Offline,
                    Status::Untrusted
                    | Status::ChangedKey
                    | Status::AuthFailed
                    | Status::HandshakeFailed
                    | Status::CommandFailed(..)
                    | Status::ExecRejected(_)
                    | Status::Uncertain(_) => Self::Issues,
                }
    }
}

pub(super) struct Row {
    pub device: Device,
    pub status: Status,
    updated: Option<SystemTime>,
}

#[derive(Default)]
pub(super) struct Results {
    pub filter: Filter,
    pub scroll: UniformListScrollHandle,
    pub indices: Vec<usize>,
    pub checked: usize,
    pub eligible: bool,
}

impl Equipment {
    pub(super) fn filter(&mut self, filter: Filter) {
        if filter == self.results.filter {
            return;
        }
        self.results.filter = filter;
        self.results.indices.clear();
        self.results.scroll = UniformListScrollHandle::default();
        self.refresh_filter();
    }

    pub(super) fn refresh_filter(&mut self) {
        let r = &mut self.results;
        let scroll = r.scroll.0.borrow().base_handle.clone();
        let offset = (-f32::from(scroll.offset().y)).max(0.);
        let first = (offset / ROW_HEIGHT) as usize;
        let anchor = r.indices.get(first).copied();
        r.indices.clear();
        r.checked = 0;
        r.eligible = false;
        for (i, row) in self.rows.iter().enumerate() {
            r.checked += usize::from(row.status == Status::Checked);
            if r.filter.includes(row.status) {
                r.indices.push(i);
                r.eligible |= row.status.eligible();
            }
        }
        // Keep the first visible device in place as rows enter or leave the filter.
        if offset > 0.
            && let Some(anchor) = anchor
        {
            let slot = r.indices.binary_search(&anchor).unwrap_or_else(|next| next);
            let y = if r.indices.is_empty() {
                0.
            } else {
                slot.min(r.indices.len() - 1) as f32 * ROW_HEIGHT + offset % ROW_HEIGHT
            };
            scroll.set_offset(point(px(0.), px(-y)));
        }
    }

    pub(in crate::workspace) fn replace_devices(
        &mut self,
        devices: impl Iterator<Item = (Device, Status)>,
    ) {
        self.results = Results::default();
        self.rows = devices
            .map(|(device, status)| Row {
                device,
                status,
                updated: None,
            })
            .collect();
        self.refresh_filter();
        self.export = Default::default();
    }

    pub(super) fn record(&mut self, index: usize, state: Status) {
        let row = &mut self.rows[index];
        row.status = state;
        row.updated = (state != Status::Pending).then(SystemTime::now);
    }

    pub(super) fn snapshot(&self) -> equipment::report::Report {
        equipment::report::Report::snapshot(self.results.indices.iter().map(|&i| {
            let row = &self.rows[i];
            (&row.device, row.status, row.updated)
        }))
    }
}

#[derive(Default)]
pub(super) struct Pass {
    pub total: usize,
    pub checked: usize,
    pub blocked: bool,
    remaining: usize,
    offline: usize,
    pub deadline: Option<Instant>,
}

impl Pass {
    pub fn start(count: usize) -> Self {
        Self {
            total: count,
            remaining: count,
            ..Default::default()
        }
    }

    pub fn observe(&mut self, status: Status, now: Instant) {
        self.deadline = None;
        self.blocked |= status.blocks_run();
        self.checked += usize::from(status == Status::Checked);
        if !matches!(status, Status::Offline | Status::Checked) {
            return;
        }
        self.offline += usize::from(status == Status::Offline);
        self.remaining -= 1;
        if self.remaining == 0 && self.offline > 0 {
            self.remaining = std::mem::take(&mut self.offline);
            self.deadline = Some(now + equipment::RETRY_INTERVAL);
        }
    }

    pub fn next_round(&self, now: Instant) -> Option<(usize, u64)> {
        let delay = self.deadline?.checked_duration_since(now)?;
        (!delay.is_zero()).then(|| {
            (
                self.remaining,
                delay.as_secs() + u64::from(delay.subsec_nanos() != 0),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn countdown_starts_only_after_the_last_device_in_each_pass() {
        let now = Instant::now();
        let mut pass = Pass::start(3);
        pass.observe(Status::Offline, now);
        pass.observe(Status::Checked, now);
        assert!(pass.next_round(now).is_none());
        pass.observe(Status::Offline, now);
        assert_eq!(pass.next_round(now), Some((2, 30)));
        assert_eq!((pass.checked, pass.total), (1, 3));
        assert_eq!(
            pass.next_round(now + Duration::from_millis(29_200)),
            Some((2, 1))
        );
        assert!(pass.next_round(now + Duration::from_secs(30)).is_none());
        pass.observe(Status::Connecting, now);
        pass.observe(Status::Offline, now);
        assert!(pass.next_round(now).is_none());
        pass.observe(Status::Checked, now);
        assert_eq!(pass.next_round(now), Some((1, 30)));
        pass.observe(Status::Checked, now);
        assert!(pass.next_round(now).is_none());
        assert_eq!((pass.checked, pass.total), (3, 3));
        assert!(!pass.blocked);
    }

    #[test]
    fn failed_commands_block_only_the_current_run() {
        let mut pass = Pass::start(1);
        pass.observe(Status::CommandFailed(1, 2), Instant::now());
        assert!(pass.blocked);
        assert_eq!(pass.checked, 0);
        assert!(pass.deadline.is_none());
        assert!(!Pass::start(2).blocked);
    }
}
