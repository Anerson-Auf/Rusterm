use super::*;
use gpui_kit::component::input::{InputEvent, TextareaState};
use rusterm_session::{
    SessionId,
    snippets::{Change, Draft, Snapshot, Snippet, Version},
};

#[cfg(test)]
mod tests;
mod view;

enum Page {
    Browse,
    Edit {
        version: Option<Version>,
        name: Entity<InputState>,
        group: Entity<InputState>,
        body: Entity<TextareaState>,
    },
    Parameters {
        version: Version,
        name: String,
        values: Vec<(String, Entity<InputState>)>,
    },
    Delete(Version, String),
}

pub(super) struct Library {
    previous: Option<FocusHandle>,
    destination: Option<SessionId>,
    query: Entity<InputState>,
    _subscription: Subscription,
    items: Snapshot,
    filtered: Option<SharedString>,
    rows: Vec<usize>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    page: Page,
    busy: bool,
    error: Option<String>,
}

impl Library {
    pub(super) fn refresh_language(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.query.update(cx, |input, cx| {
            input.set_placeholder(tr::snippet_search(), w, cx)
        });
    }

    fn filter(&mut self, selection: Option<i64>, cx: &App) {
        self.rows.clear();
        let text = self.query.read(cx).value();
        if text.len() <= 1024 {
            let query = text.trim().to_lowercase();
            self.rows.extend(
                self.items
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| entry.matches(&query))
                    .map(|(i, _)| i),
            );
        }
        self.filtered = Some(text);
        self.cursor = selection
            .and_then(|id| {
                self.rows
                    .iter()
                    .position(|&i| self.items[i].version.id == id)
            })
            .unwrap_or_default();
        self.scroll
            .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
    }

    fn selected(&self) -> Option<&Snippet> {
        self.rows.get(self.cursor).map(|&i| &self.items[i])
    }
    fn current(&self, version: Version) -> Option<&Snippet> {
        self.items.iter().find(|x| x.version == version)
    }

    fn browse(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.page = Page::Browse;
        self.error = None;
        self.query.update(cx, |input, cx| input.focus(w, cx));
    }

    fn begin(&mut self, change: Change, store: &store::Store) {
        self.busy = store.snippets(change);
        self.error = (!self.busy).then(|| tr::store_unavailable().into());
    }
}

impl Workspace {
    pub(super) fn open_snippets(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() || self.commands.is_some() {
            return;
        }
        let query = field(w, cx, tr::snippet_search());
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(library) = &mut this.snippets
            {
                if library.filtered.as_ref() != Some(&library.query.read(cx).value()) {
                    library.filter(None, cx);
                }
                cx.notify();
            }
        });
        let previous = w.focused(cx);
        let destination = self
            .current()
            .filter(|t| t.state.ready() && t.files.layout != files::Layout::Files)
            .map(|t| t.session.id);
        query.update(cx, |field, cx| field.focus(w, cx));
        let mut library = Library {
            previous,
            destination,
            query,
            _subscription: subscription,
            items: Default::default(),
            filtered: None,
            rows: vec![],
            cursor: 0,
            scroll: Default::default(),
            page: Page::Browse,
            busy: false,
            error: None,
        };
        library.begin(Change::Load, &self.store);
        self.snippets = Some(library);
        cx.notify();
    }

    pub(super) fn refresh_snippets(&mut self, items: Snapshot, cx: &mut Context<Self>) {
        if let Some(library) = &mut self.snippets {
            let selected = library.selected().map(|s| s.version.id);
            library.items = items;
            library.filter(selected, cx);
            cx.notify();
        }
    }

    pub(super) fn finish_snippets(
        &mut self,
        result: anyhow::Result<Snapshot>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = &mut self.snippets else {
            return;
        };
        library.busy = false;
        match result {
            Ok(items) => {
                let selected = match &library.page {
                    Page::Edit { version, .. } => {
                        library.query.update(cx, |q, cx| q.set_value("", w, cx));
                        version
                            .map(|v| v.id)
                            .or_else(|| items.iter().map(|s| s.version.id).max())
                    }
                    _ => library.selected().map(|s| s.version.id),
                };
                library.browse(w, cx);
                library.items = items;
                library.filter(selected, cx);
            }
            Err(error) => library.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn back_snippets(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = &mut self.snippets else {
            return;
        };
        if library.busy {
            return;
        }
        if matches!(library.page, Page::Browse) {
            if let Some(focus) = library.previous.take() {
                focus.focus(w, cx);
            }
            self.snippets = None;
        } else {
            library.browse(w, cx);
        }
        cx.notify();
    }

    fn edit_snippet(&mut self, version: Option<Version>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = self
            .snippets
            .as_mut()
            .filter(|s| !s.busy && matches!(s.page, Page::Browse))
        else {
            return;
        };
        let draft = match version {
            None => Draft::default(),
            Some(v) => {
                let Some(entry) = library.current(v) else {
                    return;
                };
                entry.draft.clone()
            }
        };
        let name = cx.new(|cx| InputState::new(w, cx).default_value(draft.name));
        name.update(cx, |input, cx| input.focus(w, cx));
        library.error = None;
        library.page = Page::Edit {
            version,
            name,
            group: cx.new(|cx| InputState::new(w, cx).default_value(draft.group)),
            body: cx.new(|cx| TextareaState::new(w, cx).default_value(draft.body)),
        };
        cx.notify();
    }

    fn save_snippet(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.snippets.as_mut().filter(|s| !s.busy) else {
            return;
        };
        let change = match &library.page {
            Page::Edit {
                version,
                name,
                group,
                body,
            } => Change::Write(
                *version,
                Draft {
                    name: name.read(cx).value().to_string(),
                    group: group.read(cx).value().to_string(),
                    body: body.read(cx).value().to_string(),
                },
            ),
            Page::Delete(version, _) => Change::Remove(*version),
            _ => return,
        };
        library.begin(change, &self.store);
        cx.notify();
    }

    fn delete_snippet(&mut self, version: Version, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(library) = &mut self.snippets
            && !library.busy
            && let Some(entry) = library.current(version)
        {
            library.page = Page::Delete(version, entry.draft.name.clone());
            library.error = None;
            self.focus.focus(w, cx);
            cx.notify();
        }
    }

    fn snippet_destination(&self) -> Option<&Tab> {
        let id = self.snippets.as_ref()?.destination?;
        self.current()
            .filter(|tab| tab.session.id == id && tab.state.ready())
    }

    fn preview_snippet(&mut self, version: Version, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.snippet_destination() else {
            return;
        };
        let Some(library) = self.snippets.as_ref().filter(|l| !l.busy) else {
            return;
        };
        let Some(entry) = library.current(version) else {
            self.snippets.as_mut().unwrap().error = Some(tr::snippet_stale().into());
            cx.notify();
            return;
        };
        let values = match &library.page {
            Page::Parameters {
                version: v, values, ..
            } if version == *v => values
                .iter()
                .map(|(_, x)| x.read(cx).value().to_string())
                .collect::<Vec<_>>(),
            Page::Browse => {
                let Ok(names) = entry.draft.parameters() else {
                    return;
                };
                if !names.is_empty() {
                    let values = names
                        .into_iter()
                        .map(|s| (s.to_owned(), field(w, cx, "")))
                        .collect::<Vec<_>>();
                    values[0].1.update(cx, |input, cx| input.focus(w, cx));
                    let name = entry.draft.name.clone();
                    let library = self.snippets.as_mut().unwrap();
                    library.page = Page::Parameters {
                        version,
                        name,
                        values,
                    };
                    library.error = None;
                    cx.notify();
                    return;
                }
                vec![]
            }
            _ => return,
        };
        match entry.draft.expand(&values) {
            Ok(text) => {
                self.paste = Some(paste::Preview::new(tab, text, w, cx));
                self.snippets = None;
                self.focus.focus(w, cx);
            }
            Err(err) => self.snippets.as_mut().unwrap().error = Some(err.to_string()),
        }
        cx.notify();
    }

    fn move_snippet(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(library) = &mut self.snippets
            && matches!(library.page, Page::Browse)
        {
            library.cursor = library
                .cursor
                .saturating_add_signed(step)
                .min(library.rows.len().saturating_sub(1));
            library
                .scroll
                .scroll_to_item(library.cursor, ScrollStrategy::Nearest);
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn snippet_keys(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = &self.snippets else {
            return;
        };
        let key = &event.keystroke;
        if key.key == "escape" {
            self.back_snippets(w, cx);
        } else if matches!(library.page, Page::Browse) {
            match key.key.as_str() {
                "up" => self.move_snippet(-1, cx),
                "down" => self.move_snippet(1, cx),
                "pageup" => self.move_snippet(-6, cx),
                "pagedown" => self.move_snippet(6, cx),
                "home" => self.move_snippet(isize::MIN, cx),
                "end" => self.move_snippet(isize::MAX, cx),
                "enter" => {
                    if let Some(row) = library.selected() {
                        self.preview_snippet(row.version, w, cx)
                    }
                }
                _ => return,
            }
        } else if key.key == "enter"
            && let Page::Parameters {
                version, values, ..
            } = &library.page
        {
            if let Some(next) = values
                .windows(2)
                .find(|p| p[0].1.focus_handle(cx).is_focused(w))
            {
                next[1].1.update(cx, |input, cx| input.focus(w, cx));
            } else {
                self.preview_snippet(*version, w, cx);
            }
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}
