use super::*;
use gpui_kit::component::input::{InputEvent, TextareaState};
use rusterm_session::SessionId;
use rusterm_sftp_engine::editor::{Document, Edit};

mod compare;
mod external;
#[cfg(test)]
mod tests;
mod view;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Editing,
    Name,
    Discard,
    Reload,
    External,
    Compare,
}

pub(in crate::workspace) struct Editor {
    session: SessionId,
    directory: String,
    name: String,
    original: Option<Arc<Document>>,
    field: Entity<TextareaState>,
    filename: Entity<InputState>,
    change: Option<Subscription>,
    mode: Mode,
    busy: bool,
    refresh: bool,
    saved: bool,
    external: Option<external::External>,
    diff: Option<compare::Comparison>,
    diff_scroll: UniformListScrollHandle,
    error: Option<String>,
}

impl Editor {
    pub(in crate::workspace) fn refresh_language(
        &self,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.filename.update(cx, |input, cx| {
            input.set_placeholder(tr::file_name(), w, cx)
        });
    }

    fn modified(&self, cx: &App) -> bool {
        self.original
            .as_ref()
            .is_some_and(|doc| self.field.read(cx).value().as_ref() != doc.text())
    }
    fn focus(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.field.update(cx, |field, cx| field.focus(w, cx));
    }
}

impl Workspace {
    pub(super) fn open_text(
        &mut self,
        directory: String,
        entry: Entry,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .current()
            .filter(|t| t.state.ready() && !t.files.busy())
        else {
            return;
        };
        if self.text_editor.is_some() || entry.directory {
            return;
        }
        if logs::large(&entry) {
            self.open_log(directory, entry.name, w, cx);
            return;
        }
        self.text_editor = Some(Editor {
            session: tab.session.id,
            directory,
            name: entry.name.clone(),
            original: None,
            field: cx.new(|cx| TextareaState::new(w, cx)),
            filename: field(w, cx, tr::file_name()),
            change: None,
            mode: Mode::Editing,
            busy: false,
            refresh: false,
            saved: false,
            external: None,
            diff: None,
            diff_scroll: Default::default(),
            error: None,
        });
        self.focus.focus(w, cx);
        self.send_edit(Edit::Open(entry), None, w, cx);
    }

    fn send_edit(
        &mut self,
        edit: Edit,
        compare: Option<compare::Source>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.current().filter(|t| t.state.ready()) else {
            return;
        };
        let id = tab.session.id;
        let channel = tab.session.files.clone();
        let Some(panel) = self
            .text_editor
            .as_mut()
            .filter(|p| p.session == id && !p.busy)
        else {
            return;
        };
        if matches!(&compare, Some(compare::Source::Draft(s)) if s.len() > rusterm_sftp_engine::editor::LIMIT)
        {
            panel.error = Some(tr::text_file_only().into());
            cx.notify();
            return;
        }
        let saving = matches!(edit, Edit::Save { .. });
        let (reply, rx) = tokio::sync::oneshot::channel();
        let job = Job {
            waiting: None,
            action: FileAction::Text { edit, reply },
            directory: panel.directory.clone(),
            conflict: Conflict::default(),
            pause: None,
            cancel: CancellationToken::new(),
        };
        let copy = panel.mode == Mode::Name;
        panel.saved = false;
        panel.error = None;
        cx.notify();
        if channel.try_send(job).is_err() {
            panel.error = Some(tr::sftp_unavailable().into());
            return;
        }
        panel.mode = Mode::Editing;
        panel.diff = None;
        panel.busy = true;
        panel.refresh |= saving;
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |view, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(tr::text_disconnected())));
            let diff = if let (Ok(server), Some(source)) = (&result, compare) {
                let current = server.text().to_owned();
                let ending = server.line_ending();
                Some(
                    executor
                        .spawn(async move { source.compare(&current, ending) })
                        .await,
                )
            } else {
                None
            };
            let _ = view.update_in(cx, |this, w, cx| {
                let Some(panel) = this.text_editor.as_mut().filter(|p| p.session == id) else {
                    return;
                };
                panel.busy = false;
                if let Some(diff) = diff {
                    let diff = match diff {
                        Ok(diff) => diff,
                        Err(error) => {
                            panel.error = Some(error.to_string().chars().take(360).collect());
                            panel.focus(w, cx);
                            cx.notify();
                            return;
                        }
                    };
                    panel.diff_scroll = Default::default();
                    panel.diff_scroll.scroll_to_item(
                        diff.first.unwrap_or(0).saturating_sub(3),
                        ScrollStrategy::Top,
                    );
                    panel.diff = Some(diff);
                    panel.mode = Mode::Compare;
                    this.focus.focus(w, cx);
                    cx.notify();
                    return;
                }
                match result {
                    Ok(doc) => {
                        panel.name = doc.name().to_owned();
                        if !saving {
                            let field = cx.new(|cx| {
                                TextareaState::new(w, cx).default_value(doc.text().to_owned())
                            });
                            panel.change =
                                Some(cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
                                    if matches!(event, InputEvent::Change)
                                        && let Some(panel) = &mut this.text_editor
                                        && panel.saved
                                    {
                                        panel.saved = false;
                                        cx.notify();
                                    }
                                }));
                            panel.field = field;
                        }
                        panel.original = Some(Arc::new(doc));
                        // A final keystroke can arrive before the read-only frame.
                        panel.saved = saving && !panel.modified(cx);
                        panel.focus(w, cx);
                    }
                    Err(e) => {
                        panel.error = Some(e.to_string().chars().take(360).collect());
                        if copy {
                            panel.mode = Mode::Name;
                            panel.filename.update(cx, |input, cx| input.focus(w, cx));
                        } else if panel.original.is_some() {
                            panel.focus(w, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn text_online(&self) -> bool {
        self.text_editor.as_ref().is_some_and(|p| {
            self.current()
                .is_some_and(|t| t.session.id == p.session && t.state.ready())
        })
    }

    fn save_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.text_editor.as_ref().filter(|p| !p.busy) else {
            return;
        };
        let Some(doc) = panel.original.clone() else {
            return;
        };
        let copy = match panel.mode {
            Mode::Name => Some(panel.filename.read(cx).value().to_string()),
            Mode::Editing if panel.modified(cx) => None,
            _ => return,
        };
        let text = panel.field.read(cx).value().to_string();
        self.send_edit(
            Edit::Save {
                original: doc,
                text,
                copy,
            },
            None,
            w,
            cx,
        );
    }

    fn text_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.text_editor.as_mut().filter(|p| !p.busy) else {
            return;
        };
        panel.mode = mode;
        panel.diff = None;
        match mode {
            Mode::Name => panel.filename.update(cx, |input, cx| {
                input.set_value("", w, cx);
                input.focus(w, cx)
            }),
            Mode::Editing => panel.focus(w, cx),
            _ => self.focus.focus(w, cx),
        }
        cx.notify();
    }

    fn reload_text(&mut self, discard: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.text_editor else {
            return;
        };
        let Some(doc) = panel.original.clone() else {
            return;
        };
        if !discard && panel.modified(cx) {
            self.text_mode(Mode::Reload, w, cx);
        } else {
            self.send_edit(Edit::Reload(doc), None, w, cx);
        }
    }

    pub(in crate::workspace) fn close_text(
        &mut self,
        discard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.text_editor.as_ref().filter(|p| !p.busy) else {
            return;
        };
        if panel.mode == Mode::External {
            return;
        }
        if !discard && panel.modified(cx) {
            self.text_mode(Mode::Discard, w, cx);
            return;
        }
        let panel = self.text_editor.take().unwrap();
        if panel.refresh
            && let Some(tab) = self.current_mut().filter(|t| t.session.id == panel.session)
        {
            tab.files.cache = Default::default();
            tab.files.cacheable = false;
            tab.request(panel.directory, FileAction::Refresh);
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn text_keys(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &self.text_editor else {
            return;
        };
        if panel.mode == Mode::External {
            return;
        }
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" if panel.mode != Mode::Editing => self.text_mode(Mode::Editing, w, cx),
            "escape" => self.close_text(false, w, cx),
            "s" if key.modifiers.control && !key.modifiers.alt && !key.modifiers.shift => {
                self.save_text(w, cx)
            }
            "enter" if panel.mode == Mode::Name => self.save_text(w, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}
