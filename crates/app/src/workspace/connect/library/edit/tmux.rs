use super::*;
use rusterm_session::{SessionId, TmuxSession};
use std::sync::Arc;

#[cfg(test)]
mod tests;

pub(super) struct Picker {
    source: Option<SessionId>,
    names: Arc<Vec<TmuxSession>>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    loading: Option<Task<()>>,
    failed: bool,
}

impl Picker {
    pub(super) fn render(&self, cx: &Context<Workspace>) -> Div {
        let names = self.names.clone();
        let cursor = self.cursor;
        let view = cx.entity();
        let hint = if self.source.is_none() {
            tr::tmux_connect()
        } else if self.loading.is_some() {
            tr::tmux_loading()
        } else if self.failed {
            tr::tmux_failed()
        } else if names.is_empty() {
            tr::tmux_empty()
        } else {
            tr::tmux_choose()
        };
        column()
            .gap_2()
            .track_focus(&self.focus)
            .child(muted(cx).child(hint))
            .when(!names.is_empty(), |el| {
                el.child(
                    uniform_list("tmux-list", names.len(), move |range, _, cx| {
                        view.update(cx, |_, cx| {
                            range
                                .map(|index| {
                                    let name = names[index].name().to_owned();
                                    row()
                                        .id(("tmux-row", index))
                                        .h(px(32.))
                                        .w_full()
                                        .px_2()
                                        .role(Role::Button)
                                        .aria_label(name.clone())
                                        .rounded_md()
                                        .cursor_pointer()
                                        .when(index == cursor, |d| d.bg(rgb(colors(cx).selection)))
                                        .hover(|d| d.bg(rgb(colors(cx).selection)))
                                        .child(div().truncate().child(name))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.choose_tmux(index, w, cx)
                                        }))
                                        .test_support()
                                })
                                .collect()
                        })
                    })
                    .track_scroll(&self.scroll)
                    .h(px(160.)),
                )
            })
            .child(
                row().justify_end().child(
                    Button::new("tmux-back")
                        .small()
                        .label(tr::back())
                        .on_click(cx.listener(|this, _, w, cx| this.cancel_edit(w, cx))),
                ),
            )
    }
}

impl Workspace {
    pub(super) fn browse_tmux(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self
            .form
            .library
            .editor
            .as_ref()
            .filter(|e| e.options_page && !self.form.library.busy)
        else {
            return;
        };
        let request = self
            .tabs
            .iter()
            .filter(|t| {
                t.shell_ready()
                    && t.profile.as_ref() == Some(&editor.profile)
                    && t.options.via == editor.via
            })
            .find_map(|t| Some((t.session.id, t.session.list_tmux()?)));
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let source = request.as_ref().map(|(id, _)| *id);
        let loading = request.map(|(session, receive)| {
            cx.spawn(async move |view, cx| {
                let result = receive.await;
                let _ = view.update(cx, |this, cx| {
                    let live = this
                        .tabs
                        .iter()
                        .any(|t| t.session.id == session && t.shell_ready());
                    if let Some(picker) = this
                        .form
                        .library
                        .editor
                        .as_mut()
                        .and_then(|e| e.picker.as_mut())
                        .filter(|p| p.source == Some(session))
                    {
                        picker.loading = None;
                        if let Ok(rows) = result
                            && live
                        {
                            picker.names = Arc::new(rows);
                        } else {
                            picker.failed = true;
                        }
                        cx.notify();
                    }
                });
            })
        });
        self.form.library.editor.as_mut().unwrap().picker = Some(Picker {
            focus,
            source,
            loading,
            names: Arc::default(),
            failed: false,
            cursor: 0,
            scroll: Default::default(),
        });
        cx.notify();
    }

    fn choose_tmux(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.form.library.editor.as_mut() else {
            return;
        };
        let Some(picker) = editor.picker.as_mut() else {
            return;
        };
        if !self
            .tabs
            .iter()
            .any(|t| Some(t.session.id) == picker.source && t.shell_ready())
        {
            picker.names = Arc::default();
            picker.failed = true;
            cx.notify();
            return;
        }
        let Some(name) = picker.names.get(index).map(|name| name.name().to_owned()) else {
            return;
        };
        editor
            .tmux
            .update(cx, |field, cx| field.set_value(name, w, cx));
        self.cancel_edit(w, cx);
    }

    pub(in crate::workspace) fn tmux_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(picker) = self
            .form
            .library
            .editor
            .as_mut()
            .and_then(|e| e.picker.as_mut())
        else {
            return false;
        };
        let last = picker.names.len().saturating_sub(1);
        let current = picker.cursor;
        match event.keystroke.key.as_str() {
            "escape" => self.cancel_edit(w, cx),
            "enter" => self.choose_tmux(current, w, cx),
            key => {
                let next = match key {
                    "up" => current.saturating_sub(1),
                    "down" => (current + 1).min(last),
                    "home" => 0,
                    "end" => last,
                    _ => return false,
                };
                if !picker.names.is_empty() {
                    picker.cursor = next;
                    picker.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                    cx.notify();
                }
            }
        }
        cx.stop_propagation();
        w.prevent_default();
        true
    }
}
