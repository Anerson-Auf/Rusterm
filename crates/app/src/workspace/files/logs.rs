use super::*;
use rusterm_session::SessionId;
use rusterm_sftp_engine::editor::log::{Page, Position};

mod search;
#[cfg(test)]
mod tests;

pub(super) fn large(entry: &Entry) -> bool {
    entry.size > rusterm_sftp_engine::editor::LIMIT as u64
}

struct Block {
    page: Page,
    lines: Vec<std::ops::Range<usize>>,
}

impl Block {
    fn new(page: Page) -> Self {
        let mut start = 0;
        let lines = page
            .text
            .split_inclusive('\n')
            .map(|s| {
                let at = start;
                start += s.len();
                at..start - usize::from(s.ends_with('\n'))
            })
            .collect();
        Self { page, lines }
    }
}

pub(in crate::workspace) struct Viewer {
    session: SessionId,
    directory: String,
    name: String,
    block: Option<Arc<Block>>,
    scroll: UniformListScrollHandle,
    loading: Option<Task<()>>,
    follow: Option<Task<()>>,
    rotated: bool,
    find: Option<Entity<InputState>>,
    search: Option<search::Search>,
    error: Option<String>,
}

impl Viewer {
    fn before(&self) -> Option<Position> {
        let start = self.block.as_ref()?.page.start;
        (start > 0).then_some(Position::Before(start))
    }
    fn after(&self) -> Option<Position> {
        let page = &self.block.as_ref()?.page;
        (page.end < page.size).then_some(Position::After(page.end))
    }
}

impl Workspace {
    pub(super) fn open_log(
        &mut self,
        directory: String,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.current() else { return };
        self.log_viewer = Some(Viewer {
            session: tab.session.id,
            directory,
            name,
            block: None,
            scroll: Default::default(),
            loading: None,
            follow: None,
            rotated: false,
            find: None,
            search: None,
            error: None,
        });
        self.focus.focus(w, cx);
        self.read_log(Position::Tail, cx);
    }

    fn toggle_log_follow(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.log_viewer else {
            return;
        };
        cx.notify();
        if panel.follow.take().is_some() {
            panel.loading = None;
            return;
        }
        if panel.loading.is_some() {
            return;
        }
        panel.rotated = false;
        panel.search = None;
        panel.find = None;
        panel.follow = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if view.update(cx, |this, cx| this.poll_log(cx)).is_err() {
                    break;
                }
            }
        }));
        self.poll_log(cx);
    }

    fn poll_log(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self
            .log_viewer
            .as_ref()
            .filter(|p| p.follow.is_some() && p.loading.is_none())
        else {
            return;
        };
        let position = panel
            .block
            .as_ref()
            .map_or(Position::Tail, |b| b.page.follow());
        self.read_log(position, cx);
    }

    fn log_page_once(&mut self, position: Position, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.log_viewer {
            if panel.follow.take().is_some() {
                panel.loading = None;
            }
            panel.rotated = false;
            panel.search = None;
        }
        self.read_log(position, cx);
    }

    fn read_log(&mut self, position: Position, cx: &mut Context<Self>) {
        let Some(panel) = self.log_viewer.as_ref().filter(|p| p.loading.is_none()) else {
            return;
        };
        let channel = self
            .current()
            .filter(|tab| tab.state.ready() && tab.session.id == panel.session)
            .map(|t| t.session.files.clone());
        let Some(panel) = &mut self.log_viewer else {
            return;
        };
        cx.notify();
        let Some(channel) = channel else {
            panel.follow = None;
            panel.error = Some(tr::session_closed().into());
            return;
        };
        let (reply, rx) = tokio::sync::oneshot::channel();
        let job = Job {
            waiting: None,
            action: FileAction::ReadLog {
                name: panel.name.clone(),
                position,
                reply,
            },
            directory: panel.directory.clone(),
            conflict: Conflict::default(),
            pause: None,
            cancel: CancellationToken::new(),
        };
        if channel.try_send(job).is_err() {
            panel.follow = None;
            panel.error = Some(tr::sftp_unavailable().into());
            return;
        }
        panel.error = None;
        panel.loading = Some(cx.spawn(async move |view, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(tr::session_closed())));
            let _ = view.update(cx, |v, cx| {
                let Some(panel) = &mut v.log_viewer else {
                    return;
                };
                panel.loading = None;
                match result {
                    Ok(None) => {}
                    Ok(Some(page)) => {
                        if let Some(search) = &mut panel.search {
                            if let Some(next) = search.check(&page) {
                                v.read_log(next, cx);
                                return;
                            }
                            if search.line.is_none() {
                                cx.notify();
                                return;
                            }
                        }
                        panel.rotated |= page.rotated;
                        let block = Block::new(page);
                        panel.scroll = Default::default();
                        if let Some(line) = panel.search.as_ref().and_then(|s| s.line) {
                            panel.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
                        } else if !matches!(position, Position::After(_))
                            && let Some(last) = block.lines.len().checked_sub(1)
                        {
                            panel.scroll.scroll_to_item(last, ScrollStrategy::Nearest);
                        }
                        panel.block = Some(Arc::new(block));
                    }
                    Err(e) => {
                        panel.follow = None;
                        panel.search = None;
                        panel.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn close_log(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.log_viewer = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn log_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &self.log_viewer else {
            return;
        };
        let position = match event.keystroke.key.as_str() {
            "f" if event.keystroke.modifiers.control => {
                self.log_find_bar(true, w, cx);
                None
            }
            "escape" if panel.find.is_some() => {
                self.log_find_bar(false, w, cx);
                None
            }
            "enter" if panel.find.is_some() => {
                self.next_log_match(cx);
                None
            }
            "home" | "end"
                if panel
                    .find
                    .as_ref()
                    .is_some_and(|input| input.focus_handle(cx).is_focused(w)) =>
            {
                return;
            }
            "escape" => {
                self.close_log(w, cx);
                None
            }
            "home" => Some(Position::After(0)),
            "end" | "f5" => Some(Position::Tail),
            "pageup" => panel.before(),
            "pagedown" => panel.after(),
            _ => return,
        };
        if let Some(position) = position {
            self.log_page_once(position, cx)
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(in crate::workspace) fn log_view(&self, panel: &Viewer, cx: &Context<Self>) -> Div {
        let title = format!("{}/{}", panel.directory.trim_end_matches('/'), panel.name);
        let busy = panel.loading.is_some();
        let action = |id: &'static str, label: &'static str, position: Option<Position>| {
            Button::new(id)
                .small()
                .label(label)
                .disabled(busy || position.is_none())
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Some(pos) = position {
                        v.log_page_once(pos, cx)
                    }
                }))
        };
        let mut view = column()
            .flex_1()
            .gap_2()
            .px_4()
            .py_2()
            .track_focus(&self.focus)
            .child(
                row()
                    .flex_shrink_0()
                    .child(Icon::new(IconName::File).text_color(rgb(colors(cx).palette.accent)))
                    .child(
                        div()
                            .id("log-path")
                            .min_w_0()
                            .flex_1()
                            .overflow_x_scroll()
                            .child(div().whitespace_nowrap().child(title)),
                    )
                    .child(
                        Button::new("log-close")
                            .small()
                            .ghost()
                            .label(tr::close())
                            .on_click(cx.listener(|v, _, w, cx| v.close_log(w, cx))),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(action(
                        "log-first",
                        tr::log_first(),
                        Some(Position::After(0)),
                    ))
                    .child(action("log-before", tr::log_before(), panel.before()))
                    .child(action("log-after", tr::log_after(), panel.after()))
                    .child(action("log-tail", tr::log_tail(), Some(Position::Tail)))
                    .child(
                        Button::new("log-follow")
                            .small()
                            .label(if panel.follow.is_some() {
                                tr::log_pause()
                            } else {
                                tr::log_follow()
                            })
                            .disabled(busy && panel.follow.is_none())
                            .when(panel.follow.is_some(), |b| b.primary())
                            .on_click(cx.listener(|v, _, _, cx| v.toggle_log_follow(cx))),
                    )
                    .child(
                        Button::new("log-find")
                            .small()
                            .label(tr::log_find())
                            .on_click(cx.listener(|v, _, w, cx| v.log_find_bar(true, w, cx))),
                    )
                    .when_some(panel.block.as_ref(), |r, b| {
                        r.child(muted(cx).child(format!(
                            "{} [{}..{}) / {}",
                            tr::log_offset(),
                            b.page.start,
                            b.page.end,
                            b.page.size
                        )))
                    }),
            )
            .when_some(panel.find.as_ref(), |v, input| {
                v.child(
                    row()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            div().min_w_0().flex_1().child(
                                Input::new(input)
                                    .id("log-query")
                                    .aria_label(tr::find_hint()),
                            ),
                        )
                        .child(
                            Button::new("log-next-match")
                                .small()
                                .label(tr::find_next())
                                .disabled(busy)
                                .on_click(cx.listener(|v, _, _, cx| v.next_log_match(cx))),
                        )
                        .child(
                            Button::new("log-cancel-search")
                                .small()
                                .label(tr::cancel())
                                .on_click(cx.listener(|v, _, w, cx| v.log_find_bar(false, w, cx))),
                        ),
                )
            })
            .when_some(
                panel
                    .search
                    .as_ref()
                    .filter(|_| !busy && panel.error.is_none()),
                |v, s| {
                    if s.done {
                        v.child(muted(cx).child(tr::log_end()))
                    } else if s.split {
                        v.child(muted(cx).child(tr::log_split()))
                    } else if s.line.is_none() {
                        v.child(muted(cx).child(tr::log_more()))
                    } else {
                        v
                    }
                },
            )
            .when(busy && panel.follow.is_none(), |v| {
                v.child(muted(cx).child(tr::log_loading()))
            })
            .when(panel.rotated, |v| {
                v.child(muted(cx).child(tr::log_rotated()))
            })
            .when_some(panel.error.as_ref(), |v, e| {
                v.child(div().text_color(rgb(colors(cx).error)).child(e.clone()))
            });
        if let Some(block) = panel.block.clone() {
            if block.lines.is_empty() {
                return view.child(muted(cx).child(tr::log_empty()));
            }
            let selected = panel.search.as_ref().and_then(|s| s.line);
            let highlight = colors(cx).selection;
            view = view.child(
                uniform_list("log-lines", block.lines.len(), move |range, _, _| {
                    range
                        .map(|index| {
                            let line = &block.page.text[block.lines[index].clone()];
                            div()
                                .id(("log-row", index))
                                .when(selected == Some(index), |d| d.bg(rgb(highlight)))
                                .h(px(23.))
                                .w_full()
                                .overflow_x_scroll()
                                .child(
                                    div()
                                        .font_family("Consolas")
                                        .whitespace_nowrap()
                                        .child(line.to_owned()),
                                )
                                .test_support()
                        })
                        .collect()
                })
                .track_scroll(&panel.scroll)
                .flex_1()
                .min_h_0(),
            );
        }
        view
    }
}
