use super::*;

#[cfg(test)]
mod tests;
use rusterm_session::SessionId;
use rusterm_sftp_engine::recovery::{Inspection, Interrupted};

#[derive(Default)]
pub(super) struct Recovery {
    pub rows: Vec<Interrupted>,
    pub visible: bool,
    checked: Option<(String, Inspection)>,
}

impl Browser {
    pub(in crate::workspace) fn set_interrupted(&mut self, rows: Vec<Interrupted>) {
        self.recovery = Recovery {
            visible: !rows.is_empty(),
            rows,
            checked: None,
        };
    }
}

impl Recovery {
    fn check(&self, item: &Interrupted) -> Option<Inspection> {
        self.checked
            .as_ref()
            .filter(|(id, _)| id == item.id())
            .map(|(_, status)| *status)
    }
}

impl Workspace {
    fn review_transfer(&mut self, id: SessionId, key: &str, forget: bool, cx: &mut Context<Self>) {
        let Some(tab) = self
            .current_mut()
            .filter(|tab| tab.session.id == id && tab.state.ready() && !tab.files.busy())
        else {
            return;
        };
        let files = &mut tab.files;
        let Some(item) = files
            .recovery
            .rows
            .iter()
            .find(|row| row.id() == key)
            .cloned()
        else {
            return;
        };
        if !forget
            && files
                .recovery
                .check(&item)
                .is_some_and(|s| s.can_resume(&item))
        {
            tab.request(tab.files.path(), FileAction::Resume(Box::new(item)));
            cx.notify();
            return;
        }
        let cancel = CancellationToken::new();
        let (reply, rx) = tokio::sync::oneshot::channel();
        let job = Job {
            waiting: None,
            directory: files.path(),
            action: FileAction::ReviewTransfer {
                item: Box::new(item),
                forget,
                reply,
            },
            pause: None,
            cancel: cancel.clone(),
            conflict: Conflict::Stop,
        };
        if tab.session.files.try_send(job).is_err() {
            files.status = Some(Notice::Error(tr::sftp_unavailable().into()));
            cx.notify();
            return;
        }
        files.transfer = false;
        files.pending = Some(cancel);
        files.status = Some(Notice::Checking);
        files.recovery.checked = None;
        let key = key.to_owned();
        cx.spawn(async move |view, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(tr::session_closed())));
            let _ = view.update(cx, |this, cx| {
                let Some(tab) = this.tabs.iter_mut().find(|tab| tab.session.id == id) else {
                    return;
                };
                let files = &mut tab.files;
                files.pending = None;
                files.status = None;
                match result {
                    Ok(Some(status)) => files.recovery.checked = Some((key, status)),
                    Ok(None) => {
                        files.recovery.rows.retain(|row| row.id() != key);
                        files.recovery.visible = !files.recovery.rows.is_empty();
                    }
                    Err(error) => files.status = Some(Notice::Error(error.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn recovery_list(
        &self,
        tab: &Tab,
        short: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = tab.session.id;
        let count = tab.files.recovery.rows.len();
        let view = cx.entity();
        uniform_list(("recoveries", tab.id), count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                let Some(tab) = this.current().filter(|t| t.session.id == id) else {
                    return Vec::new();
                };
                let files = &tab.files;
                let busy = files.busy();
                range
                    .filter_map(|index| {
                        let item = files.recovery.rows.get(index)?;
                        let checked = files.recovery.check(item);
                        let resume = checked.is_some_and(|s| s.can_resume(item));
                        let local = item.local.display();
                        let remote = &item.remote;
                        let path = if item.upload {
                            format!("{local}  →  {remote}")
                        } else {
                            format!("{remote}  →  {local}")
                        };
                        let detail = match checked {
                            None if item.waiting() => format!("{}  {}", pretty(item.total), tr::filter_waiting()),
                            None => format!("{}  {}", pretty(item.total), item.part_name()),
                            Some(s) => {
                                let size = |n: Option<u64>| {
                                    n.map(pretty)
                                        .unwrap_or_else(|| tr::recovery_missing().into())
                                };
                                let label =
                                    tr::recovery_status(size(s.partial), size(s.destination));
                                if s.source_matches {
                                    label
                                } else {
                                    format!("{}, {label}", tr::recovery_changed())
                                }
                            }
                        };
                        let key = item.id().to_owned();
                        let forget = key.clone();
                        let label = if resume {
                            tr::recovery_ready()
                        } else {
                            tr::check()
                        };
                        Some(
                            column()
                                .id(SharedString::from(format!("interrupted-{key}")))
                                .test_support()
                                .h(px(62.))
                                .px_2()
                                .py_1()
                                .child(div().text_size(px(12.)).truncate().child(path.clone()))
                                .child(
                                    row()
                                        .gap_1()
                                        .child(
                                            muted(cx)
                                                .min_w_0()
                                                .flex_1()
                                                .truncate()
                                                .child(detail.clone()),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "review-{key}"
                                            )))
                                            .xsmall()
                                            .label(label)
                                            .tooltip(format!("{path}\n{detail}"))
                                            .disabled(busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.review_transfer(id, &key, false, cx)
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "forget-{forget}"
                                            )))
                                            .xsmall()
                                            .ghost()
                                            .label(tr::recovery_forget())
                                            .tooltip(tr::forget_transfer_note())
                                            .disabled(busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.review_transfer(id, &forget, true, cx)
                                            })),
                                        ),
                                ),
                        )
                    })
                    .collect()
            })
        })
        .h(px(count.min(if short { 1 } else { 2 }) as f32 * 62.))
    }
}
