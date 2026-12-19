use super::*;
use rusterm_session::SessionId;

mod local;
mod menu;
mod properties;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    File,
    Folder,
    Rename,
    Move,
    Copy,
    Delete,
    Properties,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::File => tr::new_file(),
            Self::Folder => tr::new_folder(),
            Self::Rename => tr::rename_item(),
            Self::Move => tr::move_item(),
            Self::Copy => tr::copy_folder(),
            Self::Delete => tr::delete_item(),
            Self::Properties => tr::properties(),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::File => "create-file",
            Self::Folder => "create-folder",
            Self::Rename => "rename-item",
            Self::Move => "move-item",
            Self::Copy => "copy-folder",
            Self::Delete => "delete-item",
            Self::Properties => "properties",
        }
    }
}

pub(super) struct Draft {
    side: Side,
    directory: String,
    other: Option<String>,
    item: Option<Entry>,
    mode: Mode,
    focus: FocusHandle,
    properties: Option<properties::Inspect>,
}

impl Draft {
    pub fn hint(&self) -> &'static str {
        match self.mode {
            Mode::Move => tr::destination_folder(),
            Mode::Folder => tr::folder_name(),
            Mode::Rename if self.item.as_ref().is_some_and(|e| e.directory) => tr::folder_name(),
            _ => tr::file_name(),
        }
    }

    fn action(self, value: String) -> Option<Change> {
        Some(match self.mode {
            Mode::File => Change::NewFile(value),
            Mode::Folder => Change::NewFolder(value),
            Mode::Rename => Change::Rename(self.item?, value),
            Mode::Move => Change::Move(self.item?, value),
            Mode::Delete => Change::Delete(self.item?),
            Mode::Copy | Mode::Properties => return None,
        })
    }

    fn copy(&self, files: &Browser) -> Option<FolderCopy> {
        let item = self.item.clone().filter(|item| item.directory)?;
        let (side, direction) = match self.side {
            Side::Local => (Side::Remote, Direction::Upload),
            Side::Remote => (Side::Local, Direction::Download),
        };
        if files.directory(side)? != self.other.as_deref()? {
            return None;
        }
        Some(FolderCopy {
            item,
            local: files.local.path.clone()?,
            direction,
        })
    }

    fn current(&self, files: &Browser) -> bool {
        files.directory(self.side) == Some(&self.directory)
            && self
                .item
                .as_ref()
                .is_none_or(|e| files.contains_visible(self.side, &e.name, e.directory))
    }
}

impl Browser {
    fn directory(&self, side: Side) -> Option<&str> {
        match side {
            Side::Local => self.local.path.as_ref()?.to_str(),
            Side::Remote => self.list.as_ref().map(|list| list.path.as_str()),
        }
    }
}

impl Workspace {
    fn start_change(
        &mut self,
        side: Side,
        item: Option<Entry>,
        mode: Mode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .current_mut()
            .filter(|t| t.state.ready() && !t.files.busy())
        else {
            return;
        };
        let files = &mut tab.files;
        let Some(directory) = files.directory(side).map(str::to_owned) else {
            return;
        };
        files.draft = Some(Draft {
            side,
            directory,
            other: files.directory(side.other()).map(str::to_owned),
            item,
            mode,
            focus: cx.focus_handle(),
            properties: None,
        });
        files.location = None;
        files.status = None;
        self.change_mode(mode, w, cx);
    }

    fn change_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let files = &mut tab.files;
        let Some(draft) = &mut files.draft else {
            return;
        };
        draft.mode = mode;
        if mode == Mode::Properties {
            draft.focus.focus(w, cx);
            self.permissions(false, cx);
            return;
        }
        let value = match mode {
            Mode::Rename => draft
                .item
                .as_ref()
                .map(|item| item.name.clone())
                .unwrap_or_default(),
            Mode::Move => draft.directory.clone(),
            _ => String::new(),
        };
        files.name.update(cx, |field, cx| {
            field.set_placeholder(draft.hint(), w, cx);
            field.set_value(value, w, cx);
            if !matches!(mode, Mode::Delete | Mode::Copy) {
                field.focus(w, cx);
                field.select_all(w, cx);
            }
        });
        if matches!(mode, Mode::Delete | Mode::Copy) {
            draft.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn cancel_change(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .current_mut()
            .and_then(|tab| tab.files.draft.take())
            .is_none()
        {
            return false;
        }
        self.focus.focus(w, cx);
        cx.notify();
        true
    }

    fn edit_remote_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| t.state.ready()) else {
            return;
        };
        let Some(draft) = tab.files.draft.take() else {
            return;
        };
        if draft.side != Side::Remote || !draft.current(&tab.files) || tab.files.busy() {
            tab.files.status = Some(Notice::Error(tr::item_changed().into()));
            cx.notify();
            return;
        }
        if let Some(item) = draft.item {
            self.open_text(draft.directory, item, w, cx);
        }
    }

    fn submit_change(&mut self, expected: Mode, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| t.state.ready()) else {
            return;
        };
        let Some(draft) = tab.files.draft.take() else {
            return;
        };
        let id = tab.session.id;
        let files = &mut tab.files;
        cx.notify();
        if files.busy() || draft.mode != expected || !draft.current(files) {
            files.status = Some(Notice::Error(tr::item_changed().into()));
            return;
        }
        if expected == Mode::Copy {
            if let Some(copy) = draft.copy(files) {
                files.queue.current = Some(copy.item.name.clone());
                let path = files.path();
                tab.request(path, FileAction::CopyFolder(copy));
            } else {
                files.status = Some(Notice::Error(tr::folder_changed().into()));
            }
            self.focus.focus(w, cx);
            return;
        }
        let side = draft.side;
        let Some(action) = draft.action(files.name.read(cx).value().to_string()) else {
            return;
        };
        match side {
            Side::Local => self.apply_local(id, action, cx),
            Side::Remote => tab.request(tab.files.path(), FileAction::Change(action)),
        }
        self.focus.focus(w, cx);
    }

    fn apply_local(&mut self, id: SessionId, change: Change, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let Some(path) = tab.files.local.path.clone() else {
            return;
        };
        tab.files.local.loading = true;
        let work = cx
            .background_executor()
            .spawn(async move { local::apply(&path, change) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |this, cx| {
                let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == id) else {
                    return;
                };
                tab.files.local.loading = false;
                match result {
                    Ok(()) => this.refresh_downloads(id, cx),
                    Err(error) => tab.files.status = Some(Notice::Error(error.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn item_actions(
        tab: &Tab,
        side: Side,
        entry: &Entry,
        index: usize,
        cx: &Context<Self>,
    ) -> Button {
        let id = tab.session.id;
        let key = if side == Side::Local {
            "local-actions"
        } else {
            "remote-actions"
        };
        let item = entry.clone();
        let label = format!("{} {}", tr::file_actions(), item.name);
        icon((key, index), IconName::Settings2, tr::file_actions())
            .accessibility_label(label)
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if this.current().is_some_and(|t| t.session.id == id) {
                    this.start_change(side, Some(item.clone()), Mode::Rename, w, cx);
                }
            }))
    }

    pub(super) fn new_item_button(&self, side: Side, busy: bool, cx: &Context<Self>) -> Button {
        let id = if side == Side::Local {
            "local-new"
        } else {
            "mkdir"
        };
        icon(id, IconName::Plus, tr::new_item())
            .disabled(busy)
            .on_click(
                cx.listener(move |this, _, w, cx| {
                    this.start_change(side, None, Mode::Folder, w, cx)
                }),
            )
    }

    pub(super) fn change_panel(&self, files: &Browser, draft: &Draft, cx: &Context<Self>) -> Div {
        if let Some(state) = &draft.properties {
            return self.properties_panel(draft, state, cx);
        }
        let mode = draft.mode;
        let deleting = mode == Mode::Delete;
        let copying = mode == Mode::Copy;
        let tabs: &[Mode] =
            if draft.item.as_ref().is_some_and(|item| item.directory) && draft.other.is_some() {
                &[Mode::Rename, Mode::Move, Mode::Copy, Mode::Delete]
            } else if draft.item.is_some() {
                &[Mode::Rename, Mode::Move, Mode::Delete]
            } else {
                &[Mode::Folder, Mode::File]
            };
        let heading = if draft.side == Side::Local {
            tr::computer()
        } else {
            tr::server()
        };
        let mut editor = column()
            .gap_2()
            .max_w(px(520.))
            .w_full()
            .text_size(px(13.))
            .child(muted(cx).child(heading))
            .child(
                div()
                    .id("change-directory")
                    .overflow_x_scroll()
                    .child(div().whitespace_nowrap().child(draft.directory.clone())),
            )
            .when_some(draft.item.as_ref(), |el, entry| {
                el.child(
                    row()
                        .gap_1()
                        .child(
                            Icon::new(if entry.directory {
                                IconName::Folder
                            } else {
                                IconName::File
                            })
                            .small()
                            .text_color(rgb(colors(cx).palette.accent)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .id("change-item-name")
                                .overflow_x_scroll()
                                .child(div().whitespace_nowrap().child(entry.name.clone())),
                        )
                        .when(!entry.directory, |d| {
                            d.child(muted(cx).child(pretty(entry.size)))
                        }),
                )
            })
            .child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .when(
                        draft.side == Side::Remote
                            && draft.item.as_ref().is_some_and(|i| !i.directory),
                        |r| {
                            r.child(
                                Button::new("remote-edit-text")
                                    .small()
                                    .label(if draft.item.as_ref().is_some_and(logs::large) {
                                        tr::log_view()
                                    } else {
                                        tr::text_edit()
                                    })
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.edit_remote_text(w, cx)),
                                    ),
                            )
                        },
                    )
                    .when(draft.side == Side::Remote && draft.item.is_some(), |r| {
                        r.child(
                            Button::new(Mode::Properties.key())
                                .small()
                                .label(Mode::Properties.label())
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.change_mode(Mode::Properties, w, cx);
                                })),
                        )
                    })
                    .children(tabs.iter().copied().map(|option| {
                        Button::new(option.key())
                            .label(option.label())
                            .small()
                            .aria_selected(option == mode)
                            .when(option != mode, |button| button.ghost())
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.change_mode(option, w, cx)),
                            )
                    })),
            );
        if copying {
            editor = editor
                .child(muted(cx).child(if draft.side == Side::Local {
                    tr::to_server()
                } else {
                    tr::to_computer()
                }))
                .child(
                    div().id("copy-destination").overflow_x_scroll().child(
                        div()
                            .whitespace_nowrap()
                            .child(draft.other.clone().unwrap_or_default()),
                    ),
                )
                .child(muted(cx).child(tr::folder_copy_hint()));
        } else if deleting {
            let prompt = if draft.item.as_ref().is_some_and(|e| e.directory) {
                tr::confirm_delete_folder()
            } else {
                tr::confirm_delete_file()
            };
            editor = editor.child(div().child(prompt));
        } else {
            editor = editor.child(
                div()
                    .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        if e.keystroke.key == "enter" {
                            this.submit_change(mode, w, cx);
                            cx.stop_propagation();
                            w.prevent_default();
                        }
                    }))
                    .child(
                        Input::new(&files.name)
                            .id(if mode == Mode::Folder {
                                "folder-name"
                            } else {
                                "change-value"
                            })
                            .aria_label(draft.hint())
                            .small(),
                    ),
            );
        }
        column()
            .flex_1()
            .min_w_0()
            .p_3()
            .items_center()
            .track_focus(&draft.focus)
            .child(
                editor.child(
                    row()
                        .gap_1()
                        .justify_end()
                        .flex_wrap()
                        .child(
                            Button::new("cancel-change")
                                .label(tr::cancel())
                                .small()
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.cancel_change(w, cx);
                                })),
                        )
                        .child(
                            Button::new(if deleting {
                                "confirm-delete"
                            } else if copying {
                                "confirm-folder-copy"
                            } else {
                                "save-change"
                            })
                            .small()
                            .label(if deleting {
                                tr::delete_item()
                            } else if copying {
                                tr::copy_folder()
                            } else {
                                tr::save()
                            })
                            .when(deleting, |b| b.danger())
                            .when(!deleting, |b| b.primary())
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.submit_change(mode, w, cx)),
                            ),
                        ),
                ),
            )
    }
}
