use super::*;
use anyhow::{Result, ensure};
use rusterm_sftp_engine::local::Dropped;
use std::path::PathBuf;

#[cfg(test)]
mod tests;

const LIMIT: usize = 1_000;

pub(in crate::workspace::files) struct DropReview {
    folder: Option<String>,
    directory: String,
    items: Arc<Vec<(String, Dropped)>>,
    focus: FocusHandle,
}

fn inspect(paths: impl IntoIterator<Item = PathBuf>) -> Result<Vec<(String, Dropped)>> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    for path in paths {
        ensure!(items.len() < LIMIT, tr::drop_count());
        let (name, source) = Dropped::inspect(path)?;
        ensure!(seen.insert(name.clone()), tr::drop_names());
        items.push((name, source));
    }
    ensure!(!items.is_empty(), tr::regular_file());
    Ok(items)
}

impl Workspace {
    pub(super) fn explorer_target(
        element: Stateful<Div>,
        folder: Option<String>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        element
            .when(folder.is_none(), |el| {
                el.on_drag_move::<ExternalPaths>(|event, w, cx| {
                    // GPUI translates file drops after checking input modality. After Esc the
                    // drop target would stay unhoverable until an ordinary pointer move.
                    if w.last_input_was_keyboard() {
                        let motion = event.event.clone();
                        w.defer(cx, move |w, cx| {
                            if cx.has_active_drag()
                                && w.last_input_was_keyboard()
                                && w.mouse_position() == motion.position
                            {
                                w.dispatch_event(PlatformInput::MouseMove(motion), cx);
                            }
                        });
                    }
                })
            })
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style
                    .bg(rgb(colors(cx).selection))
                    .border_color(rgb(colors(cx).palette.accent))
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                this.review_uploads(paths, folder.clone(), w, cx);
            }))
    }

    fn review_uploads(
        &mut self,
        paths: &ExternalPaths,
        folder: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .current_mut()
            .filter(|tab| tab.state.ready() && tab.profile.is_some())
        else {
            return;
        };
        let files = &mut tab.files;
        if files.busy()
            || files.list.is_none()
            || paths.paths().is_empty()
            || folder
                .as_deref()
                .is_some_and(|s| !files.contains_visible(Side::Remote, s, true))
        {
            return;
        }
        if paths.paths().len() > LIMIT {
            files.status = Some(Notice::Error(tr::drop_count().into()));
            cx.notify();
            return;
        }
        let paths = paths.clone();
        let id = tab.session.id;
        let directory = files.path();
        files.location = None;
        files.status = Some(Notice::Checking);
        let work = cx
            .background_executor()
            .spawn(async move { inspect(paths.0) });
        files.checking_drop = Some(cx.spawn_in(w, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |this, w, cx| {
                let active = this.active;
                let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == id) else {
                    return;
                };
                let files = &mut tab.files;
                files.checking_drop = None;
                files.status = None;
                cx.notify();
                if active != Some(tab.id)
                    || !tab.state.ready()
                    || files.layout == Layout::Terminal
                    || files.busy()
                    || files.path() != directory
                {
                    return;
                }
                match result {
                    Ok(items) => {
                        let focus = cx.focus_handle();
                        focus.focus(w, cx);
                        files.drop_review = Some(DropReview {
                            folder,
                            directory,
                            items: Arc::new(items),
                            focus,
                        });
                    }
                    Err(error) => files.status = Some(Notice::Error(error.to_string())),
                }
            });
        }));
        cx.notify();
    }

    pub(in crate::workspace) fn finish_drop(
        &mut self,
        submit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.current_mut() else {
            return false;
        };
        let files = &mut tab.files;
        if !submit && files.checking_drop.take().is_some() {
            files.status = None;
            cx.notify();
            return true;
        }
        let Some(review) = files.drop_review.take() else {
            return false;
        };
        if submit
            && tab.state.ready()
            && !files.busy()
            && files.path() == review.directory
            && review
                .folder
                .as_deref()
                .is_none_or(|s| files.contains_visible(Side::Remote, s, true))
        {
            files.queue = Queue {
                items: Arc::unwrap_or_clone(review.items)
                    .into_iter()
                    .map(|(name, item)| {
                        let action = match item {
                            Dropped::File(source) => FileAction::Upload(source),
                            Dropped::Folder(copy) => FileAction::CopyFolder(copy),
                        };
                        (name, action)
                    })
                    .collect(),
                upload_folder: review.folder,
                ..Default::default()
            };
            tab.next_copy();
        }
        self.focus.focus(w, cx);
        cx.notify();
        true
    }

    pub(in crate::workspace::files) fn drop_panel(
        &self,
        tab: &Tab,
        review: &DropReview,
        cx: &Context<Self>,
    ) -> Div {
        let items = review.items.clone();
        let count = items.len();
        let folders = items
            .iter()
            .any(|(_, item)| matches!(item, Dropped::Folder(_)));
        let directory = match &review.folder {
            Some(folder) => join(&review.directory, folder).unwrap_or_default(),
            None => review.directory.clone(),
        };
        column()
            .flex_1()
            .gap_2()
            .p_3()
            .text_size(px(13.))
            .track_focus(&review.focus)
            .child(
                row()
                    .child(
                        div()
                            .id("drop-server")
                            .flex_1()
                            .min_w_0()
                            .overflow_x_scroll()
                            .child(div().whitespace_nowrap().child(tab.label())),
                    )
                    .when_some(tab.profile.as_ref(), |el, profile| {
                        el.child(muted(cx).child(format!("{} {}", tr::port(), profile.port)))
                    }),
            )
            .child(
                div()
                    .id("drop-folder")
                    .overflow_x_scroll()
                    .child(div().whitespace_nowrap().child(directory)),
            )
            .when(folders, |d| {
                d.child(muted(cx).child(tr::folder_copy_hint()))
            })
            .child(
                uniform_list("dropped-files", count, move |range, _, _| {
                    range
                        .map(|index| {
                            let (name, source) = &items[index];
                            let (icon, path) = match source {
                                Dropped::File(file) => {
                                    (IconName::File, file.path().display().to_string())
                                }
                                Dropped::Folder(copy) => (
                                    IconName::Folder,
                                    copy.local.join(name).display().to_string(),
                                ),
                            };
                            div()
                                .id(("drop-file", index))
                                .h(px(26.))
                                .w_full()
                                .overflow_x_scroll()
                                .child(
                                    row()
                                        .whitespace_nowrap()
                                        .child(Icon::new(icon).small())
                                        .child(path),
                                )
                                .test_support()
                        })
                        .collect()
                })
                .flex_1()
                .min_h_0(),
            )
            .child(
                row()
                    .justify_end()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("cancel-drop")
                            .small()
                            .label(tr::cancel())
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.finish_drop(false, w, cx);
                            })),
                    )
                    .child(
                        Button::new("upload-drop")
                            .small()
                            .primary()
                            .icon(IconName::ArrowUp)
                            .label(format!("{} ({count})", tr::to_server()))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.finish_drop(true, w, cx);
                            })),
                    ),
            )
    }
}
