use super::*;
use gpui_kit::component::input::InputEvent;

const VISIBLE: usize = 4;

#[derive(Default)]
pub(super) struct Completion {
    parent: String,
    names: Vec<String>,
    matches: Vec<usize>,
    selected: Option<usize>,
    lookup: Option<Task<()>>,
    _subscription: Option<Subscription>,
}

fn parts(side: Side, text: &str) -> Option<(&str, &str)> {
    validate_path(side, text).ok()?;
    let separator = if cfg!(windows) && side == Side::Local {
        text.rfind(['/', '\\'])?
    } else {
        text.rfind('/')?
    };
    Some(text.split_at(separator + 1))
}

fn same_directory(side: Side, parent: &str, current: &str) -> bool {
    if side == Side::Local && cfg!(windows) {
        return parent
            .replace('/', "\\")
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(current.replace('/', "\\").trim_end_matches('\\'));
    }
    parent.trim_end_matches('/') == current.trim_end_matches('/')
}

impl Completion {
    pub(super) fn watch(input: &Entity<InputState>, cx: &mut Context<Workspace>) -> Self {
        let subscription = cx.subscribe(input, |this, field, event: &InputEvent, cx| {
            if !this
                .current()
                .and_then(|t| t.files.location.as_ref())
                .is_some_and(|e| e.input == field)
            {
                return;
            }
            match event {
                InputEvent::Change => this.complete_path(cx),
                InputEvent::Blur => {
                    if let Some(editor) = this.current_mut().and_then(|t| t.files.location.as_mut())
                    {
                        editor.completion.clear();
                        cx.notify();
                    }
                }
                _ => {}
            }
        });
        Self {
            _subscription: Some(subscription),
            ..Self::default()
        }
    }

    fn clear(&mut self) {
        self.lookup = None;
        self.parent.clear();
        self.names.clear();
        self.matches.clear();
        self.selected = None;
    }

    fn filter(&mut self, side: Side, prefix: &str) {
        let insensitive = side == Side::Local && cfg!(windows);
        let needle = if insensitive {
            prefix.to_lowercase()
        } else {
            prefix.to_owned()
        };
        self.matches.clear();
        self.selected = None;
        for (i, name) in self.names.iter().enumerate() {
            let hit = needle.is_empty()
                || name.starts_with(&needle)
                || (insensitive && name.to_lowercase().starts_with(&needle));
            if hit {
                self.matches.push(i);
                if self.matches.len() == 64 {
                    break;
                }
            }
        }
    }

    fn choose(&mut self, down: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.selected = Some(match (self.selected, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        });
    }

    fn path(&self, index: usize) -> Option<String> {
        let name = self.names.get(*self.matches.get(index)?)?;
        Some(format!(
            "{}{}{}",
            self.parent,
            name,
            self.parent.chars().last()?
        ))
    }

    pub(super) fn popup(&self, cx: &Context<Workspace>) -> impl IntoElement + use<> {
        let start = (self.selected.unwrap_or(0) + 1).saturating_sub(VISIBLE);
        let scheme = colors(cx);
        let menu = column()
            .absolute()
            .left_0()
            .right_0()
            .top(px(29.))
            .occlude()
            .rounded_md()
            .shadow_md()
            .p_1()
            .bg(rgb(scheme.palette.panel))
            .border_1()
            .border_color(rgb(scheme.border))
            .children(
                self.matches
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(VISIBLE)
                    .map(|(i, &index)| {
                        let name = self.names[index].clone();
                        let active = self.selected == Some(i);
                        row()
                            .id(("folder-hint", i))
                            .role(Role::Button)
                            .aria_label(name.clone())
                            .h(px(26.))
                            .px_2()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(active, |r| r.bg(rgb(scheme.selection)))
                            .hover(move |s| s.bg(rgb(scheme.hover)))
                            .child(
                                Icon::new(IconName::FolderOpen)
                                    .small()
                                    .text_color(rgb(scheme.palette.accent)),
                            )
                            .child(div().min_w_0().flex_1().truncate().child(name))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, w, cx| {
                                    w.prevent_default();
                                    cx.stop_propagation();
                                    this.accept_folder(i, w, cx);
                                }),
                            )
                            .test_support()
                    }),
            );
        deferred(menu).with_priority(1)
    }

    pub(super) fn visible(&self) -> bool {
        !self.matches.is_empty()
    }
}

impl Workspace {
    fn complete_path(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let files = &mut tab.files;
        let Some(editor) = files.location.as_mut() else {
            return;
        };
        editor.error = None;
        let side = editor.side;
        let value = editor.input.read(cx).value();
        let hints = &mut editor.completion;
        cx.notify();
        let Some((parent, prefix)) = parts(side, &value) else {
            hints.clear();
            return;
        };
        if hints.parent == parent {
            hints.filter(side, prefix);
            return;
        }
        hints.clear();
        hints.parent = parent.into();
        let entries = match side {
            Side::Remote => files
                .list
                .as_ref()
                .filter(|l| same_directory(side, parent, &l.path))
                .map(|l| l.entries.as_slice()),
            Side::Local => files
                .local
                .path
                .as_ref()
                .filter(|p| same_directory(side, parent, &p.to_string_lossy()))
                .map(|_| files.local.entries.as_slice()),
        };
        if let Some(entries) = entries {
            hints.names = entries
                .iter()
                .take_while(|e| e.directory)
                .map(|e| e.name.clone())
                .collect();
            hints.filter(side, prefix);
            return;
        }
        let parent = parent.to_owned();
        let field_id = editor.input.entity_id();
        let session = tab.session.id;
        let remote = (side == Side::Remote).then(|| tab.session.folders(parent.clone()));
        hints.lookup = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let names = if let Some(remote) = remote {
                remote.await
            } else {
                let path = parent.clone();
                cx.background_executor()
                    .spawn(async move {
                        let (_, entries, _) = local::read(Some(path.into())).ok()?;
                        Some(
                            entries
                                .into_iter()
                                .take_while(|e| e.directory)
                                .map(|e| e.name)
                                .collect(),
                        )
                    })
                    .await
            };
            let _ = view.update(cx, |this, cx| {
                let Some(editor) = this
                    .current_mut()
                    .filter(|tab| tab.session.id == session)
                    .and_then(|t| t.files.location.as_mut())
                else {
                    return;
                };
                if editor.input.entity_id() != field_id || editor.completion.parent != parent {
                    return;
                }
                let Some(names) = names else {
                    editor.completion.clear();
                    cx.notify();
                    return;
                };
                let value = editor.input.read(cx).value();
                if let Some(prefix) = value.strip_prefix(&parent) {
                    editor.completion.names = names;
                    editor.completion.filter(side, prefix);
                    cx.notify();
                }
            });
        }));
    }

    fn accept_folder(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.current_mut().and_then(|t| t.files.location.as_mut()) else {
            return;
        };
        let Some(path) = editor.completion.path(index) else {
            return;
        };
        editor.input.update(cx, |input, cx| {
            input.set_value(path, w, cx);
            input.focus(w, cx);
        });
        self.complete_path(cx);
    }

    pub(super) fn complete_tab(
        &mut self,
        _: &gpui_kit::component::input::IndentInline,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self
            .current()
            .and_then(|t| t.files.location.as_ref())
            .filter(|e| e.completion.visible())
        {
            self.accept_folder(editor.completion.selected.unwrap_or(0), w, cx);
            cx.stop_propagation();
        } else {
            cx.propagate();
        }
    }

    pub(super) fn path_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.current_mut().and_then(|t| t.files.location.as_mut()) else {
            return;
        };
        let hints = &mut editor.completion;
        let key = event.keystroke.key.as_str();
        match key {
            "up" | "down" if hints.visible() => {
                hints.choose(key == "down");
                cx.notify();
            }
            "tab"
                if hints.visible()
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.control =>
            {
                let index = hints.selected.unwrap_or(0);
                self.accept_folder(index, w, cx);
            }
            "enter" => {
                if let Some(index) = hints.selected {
                    self.accept_folder(index, w, cx);
                }
                self.finish_location(true, w, cx);
            }
            "escape" => self.finish_location(false, w, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}

#[cfg(test)]
mod tests {
    use super::{Completion, Side, parts, same_directory};
    #[test]
    fn folders_keep_spaces_and_unicode_and_cycle() {
        let mut hints = Completion {
            parent: "/srv/".into(),
            names: vec!["R".into(), "рабочая".into(), "релиз 1".into()],
            ..Default::default()
        };
        hints.filter(Side::Remote, "р");
        assert_eq!(hints.path(0).as_deref(), Some("/srv/рабочая/"));
        hints.choose(false);
        assert_eq!(hints.selected, Some(1));
        hints.choose(true);
        assert_eq!(hints.selected, Some(0));
        hints.filter(Side::Remote, "рабочая");
        assert_eq!(hints.path(0).as_deref(), Some("/srv/рабочая/"));
        assert_eq!(parts(Side::Remote, "/var/л"), Some(("/var/", "л")));
        assert!(parts(Side::Remote, "./var").is_none());
    }
    #[cfg(windows)]
    #[test]
    fn local_prefix_matches_drive_paths_only() {
        let mut hints = Completion {
            parent: r"D:\Build\".into(),
            names: vec!["Архив".into()],
            ..Default::default()
        };
        hints.filter(Side::Local, "ар");
        assert_eq!(hints.path(0).as_deref(), Some(r"D:\Build\Архив\"));
        assert!(parts(Side::Local, r"\\server\share").is_none());
        assert!(same_directory(Side::Local, "d:/build/", r"D:\Build"));
    }
}
