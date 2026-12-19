use super::*;
use rusterm_session::{Recording, SessionId};
use std::sync::Arc;

const EXPIRY: Duration = Duration::from_secs(15 * 60);

#[derive(PartialEq, Eq)]
enum Stage {
    Confirm,
    Live,
    Stopped,
    Full,
    Saving,
}

pub(super) struct Capture {
    stage: Stage,
    data: Arc<Recording>,
    deadline: Option<Task<()>>,
    failed: bool,
}

impl Capture {
    pub(super) fn output(&mut self, packets: &[tokio_util::bytes::Bytes]) {
        if self.stage == Stage::Live
            && let Some(data) = Arc::get_mut(&mut self.data)
            && packets.iter().any(|packet| !data.append(packet))
        {
            self.stage = Stage::Full;
        }
    }

    pub(super) fn stop(&mut self) {
        if self.stage == Stage::Live {
            self.stage = Stage::Stopped;
        }
    }
}

impl Workspace {
    pub(super) fn ask_to_record(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .current_mut()
            .filter(|t| t.shell_ready() && t.capture.is_none())
        {
            tab.capture = Some(Capture {
                stage: Stage::Confirm,
                data: Default::default(),
                deadline: None,
                failed: false,
            });
            cx.notify();
        }
    }

    fn begin_recording(&mut self, session: SessionId, cx: &mut Context<Self>) {
        let Some(tab) = self
            .current_mut()
            .filter(|t| t.shell_ready() && t.session.id == session)
        else {
            return;
        };
        let Some(capture) = tab.capture.as_mut().filter(|c| c.stage == Stage::Confirm) else {
            return;
        };
        let route = tab.route.clone();
        capture.stage = Stage::Live;
        capture.deadline = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(EXPIRY).await;
            let (view, _) = route.owner();
            let _ = view.update(cx, |v, cx| {
                if let Some(tab) = v.tabs.iter_mut().find(|t| t.session.id == session) {
                    tab.capture = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn export_recording(&mut self, session: SessionId, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| t.session.id == session) else {
            return;
        };
        let Some(capture) = tab
            .capture
            .as_mut()
            .filter(|c| matches!(c.stage, Stage::Stopped | Stage::Full | Stage::Live))
        else {
            return;
        };
        capture.stage = Stage::Saving;
        let route = tab.route.clone();
        let dir = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let identity = Arc::downgrade(&capture.data);
        let selection = cx.prompt_for_new_path(&dir, Some("session.txt"));
        cx.notify();
        cx.spawn(async move |_, cx| {
            let path = selection.await.ok().and_then(Result::ok).flatten();
            let (view, _) = route.owner();
            let data = view
                .update(cx, |v, cx| {
                    let capture = v
                        .tabs
                        .iter_mut()
                        .find(|t| t.session.id == session)?
                        .capture
                        .as_mut()?;
                    if capture.stage != Stage::Saving
                        || !std::sync::Weak::ptr_eq(&identity, &Arc::downgrade(&capture.data))
                    {
                        return None;
                    }
                    if path.is_none() {
                        capture.stage = Stage::Stopped;
                        cx.notify();
                        return None;
                    }
                    Some(capture.data.clone())
                })
                .ok()
                .flatten();
            let (Some(data), Some(path)) = (data, path) else {
                return;
            };
            let saved = cx
                .background_executor()
                .spawn(async move { data.export(&path).is_ok() })
                .await;
            let (view, _) = route.owner();
            let _ = view.update(cx, |v, cx| {
                if let Some(tab) = v.tabs.iter_mut().find(|t| t.session.id == session)
                    && let Some(c) = tab.capture.as_mut().filter(|c| {
                        c.stage == Stage::Saving
                            && std::sync::Weak::ptr_eq(&identity, &Arc::downgrade(&c.data))
                    })
                {
                    if saved {
                        tab.capture = None;
                    } else {
                        c.failed = true;
                        c.stage = Stage::Stopped;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn recording_bar(&self, tab: &Tab, cx: &Context<Self>) -> Option<Div> {
        let capture = tab.capture.as_ref()?;
        let id = tab.session.id;
        let label = match capture.stage {
            Stage::Confirm => tr::record_warning(),
            Stage::Live => tr::record_active(),
            Stage::Full => tr::record_full(),
            Stage::Saving => tr::record_saving(),
            Stage::Stopped if capture.failed => tr::record_error(),
            Stage::Stopped => tr::record_stopped(),
        };
        let enabled = self.active == Some(tab.id) && capture.stage != Stage::Saving;
        Some(
            row()
                .gap_1()
                .px_3()
                .py_2()
                .flex_shrink_0()
                .bg(rgb(colors(cx).palette.panel))
                .child(div().min_w_0().flex_1().child(label))
                .when(capture.stage != Stage::Confirm, |r| {
                    r.child(muted(cx).child(files::pretty(capture.data.bytes() as u64)))
                })
                .when(enabled, |r| {
                    r.child(
                        Button::new("record-discard")
                            .small()
                            .label(if capture.stage == Stage::Confirm {
                                tr::cancel()
                            } else {
                                tr::discard()
                            })
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(t) = v.current_mut().filter(|t| t.session.id == id) {
                                    t.capture = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .when(capture.stage == Stage::Live, |r| {
                        r.child(
                            Button::new("record-stop")
                                .small()
                                .label(tr::record_stop())
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if let Some(c) = v
                                        .current_mut()
                                        .filter(|t| t.session.id == id)
                                        .and_then(|t| t.capture.as_mut())
                                    {
                                        c.stop();
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .when_else(
                        capture.stage == Stage::Confirm,
                        |r| {
                            r.child(
                                Button::new("record-begin")
                                    .small()
                                    .primary()
                                    .disabled(!tab.shell_ready())
                                    .label(tr::record_start())
                                    .on_click(
                                        cx.listener(move |v, _, _, cx| v.begin_recording(id, cx)),
                                    ),
                            )
                        },
                        |r| {
                            r.child(
                                Button::new("record-save")
                                    .small()
                                    .primary()
                                    .label(tr::record_save())
                                    .on_click(
                                        cx.listener(move |v, _, _, cx| v.export_recording(id, cx)),
                                    ),
                            )
                        },
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests;
