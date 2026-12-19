mod completion;
use super::*;
use std::path::Path;

pub(super) struct Location {
    side: Side,
    input: Entity<InputState>,
    trail: Arc<crumbs::Trail>,
    completion: completion::Completion,
    error: Option<&'static str>,
}

impl Location {
    pub(super) fn refresh_language(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        let hint = match self.side {
            Side::Local => tr::open_local_path(),
            Side::Remote => tr::open_remote_path(),
        };
        self.input
            .update(cx, |field, cx| field.set_placeholder(hint, w, cx));
        if self.error.is_some() {
            self.error = validate_path(self.side, self.input.read(cx).value().as_ref()).err();
        }
    }
}

pub(super) fn validate_path(side: Side, path: &str) -> Result<(), &'static str> {
    if path.chars().any(char::is_control) {
        return Err(tr::path_controls());
    }
    match side {
        Side::Remote if !path.starts_with('/') => Err(tr::remote_root()),
        Side::Local if !rusterm_sftp_engine::local::absolute(Path::new(path)) => {
            Err(tr::local_root())
        }
        _ => Ok(()),
    }
}

impl Browser {
    pub(in crate::workspace) fn workspace_folders(
        &self,
        saved: &rusterm_session::layout::Folders,
    ) -> rusterm_session::layout::Folders {
        rusterm_session::layout::Folders {
            local: self
                .local
                .path
                .as_deref()
                .and_then(Path::to_str)
                .map(str::to_owned)
                .or_else(|| saved.local.clone()),
            remote: self
                .list
                .as_ref()
                .map(|listing| listing.path.clone())
                .or_else(|| saved.remote.clone()),
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn review_folder(
        &mut self,
        local: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .current()
            .filter(|t| t.state.ready() && t.files.layout != Layout::Terminal)
        else {
            return;
        };
        let (side, label, path) = if local {
            (
                Side::Local,
                tr::open_local_path(),
                tab.saved_folders.local.clone(),
            )
        } else {
            (
                Side::Remote,
                tr::open_remote_path(),
                tab.saved_folders.remote.clone(),
            )
        };
        if let Some(path) = path {
            self.edit_path(side, label, path.into(), w, cx);
        }
    }

    fn edit_path(
        &mut self,
        side: Side,
        label: &'static str,
        path: SharedString,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.current_mut().filter(|t| !t.files.busy()) else {
            return;
        };
        let input = field(w, cx, label);
        input.update(cx, |f, cx| {
            f.set_value(path.clone(), w, cx);
            f.focus(w, cx);
            f.select_all(w, cx);
        });
        tab.files.location = Some(Location {
            side,
            completion: completion::Completion::watch(&input, cx),
            input,
            trail: Arc::new(crumbs::Trail::new(side, path.clone())),
            error: None,
        });
        cx.notify();
    }

    fn path_button(
        &self,
        side: Side,
        path: SharedString,
        busy: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, label) = match side {
            Side::Local => ("local-path", tr::open_local_path()),
            Side::Remote => ("remote-path", tr::open_remote_path()),
        };
        let display = if path.is_empty() {
            tr::path().into()
        } else {
            SharedString::from(crumbs::leaf(side, &path).to_owned())
        };
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(format!("{label} {path}"))
            .flex_1()
            .min_w(px(48.))
            .px_1()
            .py_1()
            .child(div().truncate().text_ellipsis_start().child(display))
            .when(!busy, |d| {
                d.focusable()
                    .tab_stop(true)
                    .cursor(CursorStyle::IBeam)
                    .hover(|s| s.underline())
                    .focus_visible(|s| s.underline())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.edit_path(side, label, path.clone(), w, cx);
                    }))
            })
            .test_support()
    }

    fn finish_location(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let Some(mut location) = tab.files.location.take() else {
            return;
        };
        if open && !tab.files.busy() {
            let path = location.input.read(cx).value().to_string();
            if let Err(message) = validate_path(location.side, &path) {
                location.error = Some(message);
                location.input.update(cx, |f, cx| f.focus(w, cx));
                tab.files.location = Some(location);
                cx.notify();
                return;
            }
            match location.side {
                Side::Remote => tab.request(path, FileAction::List),
                Side::Local => {
                    let id = tab.session.id;
                    self.read_local(id, Some(path.into()), Navigation::Open, cx);
                }
            }
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn location_row(
        &self,
        browser: &Browser,
        side: Side,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        if let Some(editor) = browser.location.as_ref().filter(|e| e.side == side) {
            return self.path_editor(editor, cx);
        }
        let busy = browser.busy();
        let local = side == Side::Local;
        let (path, parent, [back, forward, up, copy_path, refresh]) = if local {
            let path = browser.local.path.as_deref();
            (
                path.map(|p| p.display().to_string()).unwrap_or_default(),
                path.and_then(Path::parent).is_some(),
                [
                    "local-back",
                    "local-forward",
                    "local-up",
                    "copy-local-path",
                    "refresh-local",
                ],
            )
        } else {
            let path = browser
                .displayed()
                .map(|list| list.path.clone())
                .unwrap_or_default();
            let parent = !path.is_empty() && path != "/";
            (
                path,
                parent,
                [
                    "remote-back",
                    "remote-forward",
                    "up",
                    "copy-path",
                    "refresh",
                ],
            )
        };
        let path = SharedString::from(path);
        let copy = path.clone();
        row()
            .gap_1()
            .children(
                [
                    (back, IconName::ChevronLeft, tr::back(), Navigation::Back),
                    (
                        forward,
                        IconName::ChevronRight,
                        tr::forward(),
                        Navigation::Forward,
                    ),
                ]
                .map(|(id, glyph, label, direction)| {
                    let available = if local {
                        browser.local.history.target(direction).is_some()
                    } else {
                        browser.history.target(direction).is_some()
                    };
                    icon(id, glyph, label)
                        .disabled(busy || !available)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.follow_history(side, direction, cx)
                        }))
                }),
            )
            .child(
                icon(up, IconName::ArrowUp, tr::up())
                    .disabled(busy || !parent)
                    .on_click(cx.listener(move |this, _, _, cx| this.load_folder(side, true, cx))),
            )
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .children(Self::breadcrumbs(side, &path, width, busy, cx))
                    .child(self.path_button(side, path, busy, cx)),
            )
            .child(
                icon(copy_path, IconName::Copy, tr::copy_path())
                    .disabled(copy.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()));
                        if let Some(t) = this.current_mut() {
                            t.files.status = Some(Notice::Copied);
                        }
                        cx.notify();
                    })),
            )
            .child(
                icon(refresh, IconName::RefreshCw, tr::refresh())
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.load_folder(side, false, cx))),
            )
    }

    fn load_folder(&mut self, side: Side, up: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| !t.files.busy()) else {
            return;
        };
        match side {
            Side::Local => {
                let id = tab.session.id;
                let mut path = tab.files.local.path.clone();
                if up && !path.as_mut().is_some_and(|p| p.pop()) {
                    return;
                }
                self.read_local(id, path, Navigation::Open, cx);
            }
            Side::Remote => {
                let mut path = tab.files.path();
                if up {
                    let Some(end) = path.rfind('/') else { return };
                    path.truncate(end.max(1));
                }
                tab.request(path, FileAction::List);
                cx.notify();
            }
        }
    }

    fn path_editor(&self, editor: &Location, cx: &Context<Self>) -> Div {
        let label = if editor.side == Side::Remote {
            tr::remote_path()
        } else {
            tr::local_path()
        };
        column()
            .relative()
            .gap_1()
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    this.finish_location(false, w, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .child(
                row()
                    .gap_1()
                    .on_action(cx.listener(Self::complete_tab))
                    .capture_key_down(cx.listener(Self::path_key))
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&editor.input)
                                .id("location-input")
                                .aria_label(label)
                                .small(),
                        ),
                    )
                    .child(
                        icon("location-open", IconName::ArrowRight, tr::open_folder()).on_click(
                            cx.listener(|this, _, w, cx| this.finish_location(true, w, cx)),
                        ),
                    )
                    .child(
                        icon("location-cancel", IconName::Close, tr::cancel()).on_click(
                            cx.listener(|this, _, w, cx| this.finish_location(false, w, cx)),
                        ),
                    ),
            )
            .when(editor.completion.visible(), |d| {
                d.child(editor.completion.popup(cx))
            })
            .when(!editor.completion.visible(), |d| {
                d.child(self.ancestor_list(editor.side, &editor.trail, cx))
            })
            .when_some(editor.error, |d, error| {
                d.child(div().text_size(px(12.)).child(error))
            })
    }

    fn follow_history(&mut self, side: Side, direction: Navigation, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|tab| !tab.files.busy()) else {
            return;
        };
        match side {
            Side::Remote => {
                tab.navigate_remote(direction);
                cx.notify();
            }
            Side::Local => {
                if let Some(target) = tab.files.local.history.target(direction).cloned() {
                    let id = tab.session.id;
                    self.read_local(id, Some(target), direction, cx);
                }
            }
        }
    }

    pub(super) fn navigation_buttons(
        mut pane: Stateful<Div>,
        side: Side,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        for (button, direction) in [
            (NavigationDirection::Back, Navigation::Back),
            (NavigationDirection::Forward, Navigation::Forward),
        ] {
            pane = pane.on_mouse_down(
                MouseButton::Navigate(button),
                cx.listener(move |this, _, _, cx| {
                    this.follow_history(side, direction, cx);
                    cx.stop_propagation();
                }),
            );
        }
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::{Side, validate_path};

    #[test]
    fn local_and_remote_paths_must_be_absolute() {
        for path in ["/", "/srv/agent releases", "/var/журнал"] {
            assert!(validate_path(Side::Remote, path).is_ok());
        }
        for path in [
            "",
            "folder",
            "sftp://node/home",
            "/var/log\0",
            "D:\\Build",
            "/\n",
        ] {
            assert!(validate_path(Side::Remote, path).is_err());
        }
        assert!(validate_path(Side::Local, env!("CARGO_MANIFEST_DIR")).is_ok());
        assert!(validate_path(Side::Local, "Downloads").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_location_bar_accepts_drive_paths_only() {
        assert!(validate_path(Side::Local, r"C:\Release files").is_ok());
        for path in [
            r"D:files",
            r"\logs",
            r"\\server\share",
            r"\\.\PIPE\path",
            r"\\?\C:\temp",
        ] {
            assert!(validate_path(Side::Local, path).is_err());
        }
    }
}
