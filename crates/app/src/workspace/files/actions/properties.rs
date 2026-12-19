use super::*;
#[cfg(test)]
mod tests;
use rusterm_sftp_engine::Properties;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Inspect {
    request: Option<(Uuid, tokio_util::sync::DropGuard)>,
    original: Option<Properties>,
    bits: u32,
    error: Option<String>,
    saved: bool,
}

impl Workspace {
    pub(super) fn permissions(&mut self, write: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| t.state.ready()) else {
            return;
        };
        let Some(draft) = tab.files.draft.as_ref().filter(|d| {
            d.side == Side::Remote && d.mode == Mode::Properties && d.current(&tab.files)
        }) else {
            return;
        };
        let Some(entry) = draft.item.clone() else {
            return;
        };
        let directory = draft.directory.clone();
        let state = tab
            .files
            .draft
            .as_mut()
            .unwrap()
            .properties
            .get_or_insert_with(Default::default);
        if state.request.is_some() {
            return;
        }
        let change = if write {
            let Some(seen) = state
                .original
                .filter(|s| s.editable() && s.mode != state.bits)
            else {
                return;
            };
            Some((seen, state.bits))
        } else {
            None
        };
        let cancel = CancellationToken::new();
        let id = Uuid::new_v4();
        let (reply, rx) = tokio::sync::oneshot::channel();
        state.request = Some((id, cancel.clone().drop_guard()));
        state.error = None;
        state.saved = false;
        let job = Job {
            waiting: None,
            action: FileAction::Properties {
                entry,
                change,
                reply,
            },
            directory,
            conflict: Conflict::default(),
            pause: None,
            cancel,
        };
        cx.notify();
        if tab.session.files.try_send(job).is_err() {
            state.request = None;
            state.error = Some(tr::sftp_unavailable().into());
            return;
        }
        let session = tab.session.id;
        cx.spawn(async move |view, cx| {
            let result = rx.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(if write {
                    tr::mode_unconfirmed()
                } else {
                    tr::sftp_unavailable()
                }))
            });
            let _ = view.update(cx, |this, cx| {
                let Some(state) = this
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == session)
                    .and_then(|t| t.files.draft.as_mut())
                    .and_then(|d| d.properties.as_mut())
                    .filter(|s| s.request.as_ref().is_some_and(|(key, _)| *key == id))
                else {
                    return;
                };
                state.request = None;
                match result {
                    Ok(attrs) => {
                        state.original = Some(attrs);
                        state.bits = attrs.mode;
                        state.saved = write;
                    }
                    Err(error) => {
                        state.error = Some(error.to_string());
                        state.original = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_permission(&mut self, mask: u32, cx: &mut Context<Self>) {
        let Some(state) = self
            .current_mut()
            .and_then(|t| t.files.draft.as_mut())
            .and_then(|d| d.properties.as_mut())
            .filter(|s| s.request.is_none() && s.original.is_some_and(|p| p.editable()))
        else {
            return;
        };
        state.saved = false;
        state.bits ^= mask;
        cx.notify();
    }

    pub(super) fn properties_panel(
        &self,
        draft: &Draft,
        state: &Inspect,
        cx: &Context<Self>,
    ) -> Div {
        let busy = state.request.is_some();
        let enabled = !busy
            && state
                .original
                .is_some_and(|a| a.editable() && a.mode != state.bits);
        let mut content = column()
            .gap_1()
            .max_w(px(450.))
            .w_full()
            .text_size(px(13.))
            .child(
                row()
                    .child(div().min_w_0().flex_1().truncate().child(tr::properties()))
                    .child(
                        icon("close-properties", IconName::Close, tr::close()).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.cancel_change(w, cx);
                            }),
                        ),
                    ),
            )
            .when_some(draft.item.as_ref(), |d, item| {
                d.child(
                    div()
                        .truncate()
                        .text_ellipsis_start()
                        .child(join(&draft.directory, &item.name).unwrap_or_default()),
                )
                .when(!item.directory, |d| {
                    d.child(muted(cx).child(tr::bytes(item.size)))
                })
            });
        if let Some(attrs) = state.original {
            let number = |id: Option<u32>| id.map(|n| n.to_string()).unwrap_or_else(|| "?".into());
            content = content.child(
                row()
                    .child(muted(cx).child(format!(
                        "UID {}  GID {}",
                        number(attrs.uid),
                        number(attrs.gid)
                    )))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("mode-preview")
                            .child(format!("{:04o} → {:04o}", attrs.mode, state.bits))
                            .test_support(),
                    ),
            );
            for (shift, who) in [
                (6, tr::mode_owner()),
                (3, tr::mode_group()),
                (0, tr::mode_others()),
            ] {
                content = content.child(
                    row()
                        .gap_1()
                        .child(div().flex_1().min_w_0().truncate().child(who))
                        .children(
                            [
                                (4, "r", tr::mode_read()),
                                (2, "w", tr::mode_write()),
                                (1, "x", tr::mode_exec()),
                            ]
                            .map(|(bit, letter, action)| {
                                let mask = bit << shift;
                                let on = state.bits & mask != 0;
                                Button::new(("permission", mask as usize))
                                    .small()
                                    .label(letter)
                                    .aria_selected(on)
                                    .accessibility_label(format!("{who}, {action}"))
                                    .tooltip(action)
                                    .disabled(busy || !attrs.editable())
                                    .when(on, |b| b.primary())
                                    .when(!on, |b| b.ghost())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_permission(mask, cx)
                                    }))
                            }),
                        ),
                );
            }
            if !attrs.editable() {
                content = content.child(muted(cx).child(tr::mode_read_only()));
            }
        }
        content = content
            .when(busy, |d| {
                d.child(muted(cx).child(tr::checking_properties()))
            })
            .when(state.saved, |d| d.child(muted(cx).child(tr::mode_saved())))
            .when_some(state.error.clone(), |d, e| {
                d.child(muted(cx).text_color(rgb(colors(cx).error)).child(e))
            })
            .child(
                Button::new("apply-permissions")
                    .small()
                    .primary()
                    .disabled(!enabled)
                    .label(tr::mode_apply())
                    .on_click(cx.listener(|this, _, _, cx| this.permissions(true, cx))),
            );
        column()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .track_focus(&draft.focus)
            .child(
                div()
                    .id("properties-scroll")
                    .overflow_y_scroll()
                    .p_2()
                    .min_h_0()
                    .child(content),
            )
    }
}
