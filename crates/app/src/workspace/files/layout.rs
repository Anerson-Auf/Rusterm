use super::*;

pub(in crate::workspace) use rusterm_session::layout::View as Layout;

#[derive(Clone)]
pub(in crate::workspace) struct Divider;

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Workspace {
    pub(in crate::workspace) fn set_layout(
        &mut self,
        layout: Layout,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.current().map(|tab| tab.session.id) else {
            return;
        };
        self.apply_file_layout(id, layout, cx);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn apply_file_layout(
        &mut self,
        id: rusterm_session::SessionId,
        layout: Layout,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|t| t.session.id == id)
            .filter(|t| t.profile.is_some() && t.state.ready())
        else {
            return;
        };
        if tab.file_only && layout != Layout::Files {
            return;
        }
        if layout != Layout::Terminal && self.pair.is_some_and(|pair| pair.contains(&tab.id)) {
            self.pair = None;
        }
        if layout == Layout::Terminal {
            tab.files.pause_follow();
        }
        tab.files.layout = layout;
        tab.files.bookmarks = None;
        tab.files.draft = None;
        tab.files.drop_review = None;
        tab.files.relay = None;
        if tab.files.checking_drop.take().is_some() {
            tab.files.status = None;
        }
        tab.files.location = None;
        if layout != Layout::Terminal {
            if tab.files.list.is_none() {
                tab.request(".".into(), FileAction::List);
            }
            if tab.files.local.path.is_none() && !tab.files.local.loading {
                let id = tab.session.id;
                self.read_local(id, None, Navigation::Open, cx);
            }
        }
    }

    pub(in crate::workspace) fn file_modes(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let small = w.viewport_size().width < px(760.);
        row()
            .gap_0()
            .p_0p5()
            .rounded_md()
            .bg(rgb(colors(cx).palette.background))
            .children(
                [
                    (
                        "terminal-only",
                        Layout::Terminal,
                        tr::terminal(),
                        IconName::SquareTerminal,
                    ),
                    (
                        "together",
                        Layout::Together,
                        tr::together(),
                        IconName::PanelRight,
                    ),
                    ("files", Layout::Files, tr::files(), IconName::FolderOpen),
                ]
                .map(|(key, mode, label, glyph)| {
                    let active = tab.files.layout == mode;
                    Button::new(key)
                        .small()
                        .icon(glyph)
                        .accessibility_label(label)
                        .tooltip(label)
                        .when(!small, |b| b.label(label))
                        .aria_selected(active)
                        .ghost()
                        .when(active, |b| {
                            b.bg(rgb(colors(cx).selection))
                                .text_color(rgb(colors(cx).palette.accent))
                        })
                        .on_click(cx.listener(move |this, _, w, cx| this.set_layout(mode, w, cx)))
                }),
            )
    }

    pub(in crate::workspace) fn workspace_files(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = f32::from(w.viewport_size().width) - navigation::RAIL;
        let full = tab.files.layout == Layout::Files;
        let paired = full || width >= 832.;
        let space = if full {
            width
        } else if paired {
            (width
                * tab
                    .files
                    .restored_split
                    .unwrap_or_else(|| self.file_layout.split()))
            .clamp(526., width - 298.)
        } else {
            258.
        };
        let files = &tab.files;
        let mut group = column()
            .h_full()
            .min_w_0()
            .flex_1()
            .bg(rgb(colors(cx).palette.panel))
            .child(self.transfer_buttons(files, paired, cx))
            .when(files.choosing_conflict && !files.busy(), |d| {
                d.child(self.conflict_buttons(files, cx))
            });
        let mut panes = row().flex_1().items_stretch().min_h_0().gap_0();
        let width = if paired { space / 2. } else { space };
        if let Some(panel) = &files.bookmarks {
            panes = panes.child(self.bookmark_panel(tab, panel, cx));
        } else if let Some(review) = &files.drop_review {
            panes = panes.child(self.drop_panel(tab, review, cx));
        } else if let Some(review) = &files.relay {
            panes = panes.child(self.relay_panel(tab, review, cx));
        } else if let Some(draft) = &files.draft {
            panes = panes.child(self.change_panel(files, draft, cx));
        } else {
            if paired {
                panes = panes
                    .child(self.local_panel(tab, width, cx))
                    .child(div().w(px(1.)).bg(rgb(colors(cx).border)));
            }
            panes = panes.child(self.file_panel(tab, width, cx));
        }
        group = group.child(panes);
        if files.has_transfers() && files.relay.is_none() {
            group =
                group.child(self.activity(tab, !paired, w.viewport_size().height < px(570.), cx));
        }
        if files.pending.is_some() && !files.transfer {
            let status = if files.queue.refreshing {
                tr::refreshing_queue()
            } else if !files.reading {
                tr::changing_item()
            } else if files.preview.as_ref().is_some_and(|p| p.cached) {
                tr::cached_folder()
            } else {
                tr::reading_folder()
            };
            group = group.child(
                row()
                    .px_2()
                    .py_1()
                    .child(muted(cx).min_w_0().flex_1().truncate().child(status))
                    .when(files.reading, |d| {
                        d.child(
                            icon(
                                "stop-reading-folder",
                                IconName::Close,
                                if files.queue.refreshing {
                                    tr::stop_queue()
                                } else {
                                    tr::stop_folder()
                                },
                            )
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(tab) = this.current() {
                                    tab.files.cancel();
                                }
                            })),
                        )
                    }),
            );
        }
        group = group.when_some(files.status.as_ref().map(Notice::text), |d, status| {
            d.child(
                muted(cx)
                    .px_2()
                    .py_1()
                    .max_h(px(66.))
                    .overflow_hidden()
                    .child(status),
            )
        });
        row()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .h_full()
            .when(full, |d| d.flex_1().min_w_0().track_focus(&self.focus))
            .when(!full, |d| d.w(px(space)).flex_shrink_0())
            .when(paired && !full, |d| {
                d.child(
                    div()
                        .id("files-divider")
                        .h_full()
                        .w(px(6.))
                        .flex_shrink_0()
                        .bg(rgb(colors(cx).border))
                        .cursor(CursorStyle::ResizeLeftRight)
                        .hover(|s| s.bg(rgb(colors(cx).palette.accent)))
                        .on_drag(Divider, |d, _, _, cx| cx.new(|_| d.clone()))
                        .test_support(),
                )
            })
            .child(group)
    }

    pub(in crate::workspace) fn resize_files(
        &mut self,
        e: &DragMoveEvent<Divider>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = f32::from(w.viewport_size().width) - navigation::RAIL;
        if width >= 832.
            && self
                .current()
                .is_some_and(|t| t.files.layout == Layout::Together)
        {
            self.file_layout.set_split(
                ((width + navigation::RAIL - f32::from(e.event.position.x))
                    .clamp(526., width - 298.))
                    / width,
            );
            if let Some(tab) = self.current_mut() {
                tab.files.restored_split = None;
            }
            cx.notify();
        }
    }
}
