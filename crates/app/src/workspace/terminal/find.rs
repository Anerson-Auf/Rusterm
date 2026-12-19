use super::*;
use gpui_kit::component::input::InputEvent;

enum Status {
    Idle,
    TooLong,
    Matches(usize, usize),
}

pub(in crate::workspace) struct Bar {
    input: Entity<InputState>,
    result: Status,
    search: rusterm_terminal::Search,
    _change: Subscription,
}

impl Bar {
    pub(in crate::workspace) fn refresh_language(
        &self,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.input.update(cx, |input, cx| {
            input.set_placeholder(tr::find_hint(), w, cx)
        });
    }

    pub(super) fn render(&self, cx: &Context<Workspace>) -> Div {
        let status = match self.result {
            Status::Idle => String::new(),
            Status::Matches(_, 0) => tr::find_none().to_owned(),
            Status::Matches(index, count) => format!("{index} / {count}"),
            Status::TooLong => tr::find_limit().to_owned(),
        };
        row()
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .border_b_1()
            .border_color(rgb(colors(cx).border))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                match key.key.as_str() {
                    "escape" => this.close_find(w, cx),
                    _ if binding(key, cx) == Some(Binding::Find) => this.open_find(w, cx),
                    "enter" => this.step_find(key.modifiers.shift, w, cx),
                    _ => return,
                }
                cx.stop_propagation();
                w.prevent_default();
            }))
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.input)
                        .id("terminal-query")
                        .aria_label(tr::find_hint())
                        .small(),
                ),
            )
            .child(
                Button::new("match-case")
                    .small()
                    .label("Aa")
                    .tooltip(tr::match_case())
                    .accessibility_label(tr::match_case())
                    .aria_selected(!self.search.ignore_case())
                    .when(!self.search.ignore_case(), |b| b.primary())
                    .on_click(cx.listener(|v, _, w, cx| {
                        if let Some(bar) = &mut v.find {
                            bar.search.set_ignore_case(!bar.search.ignore_case());
                        }
                        v.step_find(false, w, cx);
                    })),
            )
            .child(muted(cx).child(status))
            .child(
                Button::new("watch-start")
                    .small()
                    .label(tr::watch_start())
                    .tooltip(tr::watch_hint())
                    .on_click(cx.listener(|this, _, w, cx| this.watch_query(w, cx))),
            )
            .child(
                icon("previous-match", IconName::ArrowUp, tr::find_previous())
                    .on_click(cx.listener(|this, _, w, cx| this.step_find(true, w, cx))),
            )
            .child(
                icon("next-match", IconName::ArrowDown, tr::find_next())
                    .on_click(cx.listener(|this, _, w, cx| this.step_find(false, w, cx))),
            )
            .child(
                icon("close-find", IconName::Close, tr::close())
                    .on_click(cx.listener(|this, _, w, cx| this.close_find(w, cx))),
            )
    }
}

impl Workspace {
    pub(in crate::workspace) fn open_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let bar = self.find.get_or_insert_with(|| {
            let input = field(w, cx, tr::find_hint());
            let change = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(find) = &mut this.find
                {
                    find.result = Status::Idle;
                    cx.notify();
                }
            });
            Bar {
                input,
                result: Status::Idle,
                search: Default::default(),
                _change: change,
            }
        });
        bar.input.update(cx, |input, cx| {
            input.focus(w, cx);
            input.select_all(w, cx);
        });
        cx.notify();
    }

    fn watch_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.find else { return };
        let query = bar.input.read(cx).value();
        let Some(tab) = self.current_mut().filter(|t| t.shell_ready()) else {
            return;
        };
        if let Some(watch) = steps::watch::Watch::new(query) {
            tab.watch = Some(watch);
            self.close_find(w, cx);
        } else {
            tab.error = Some(tr::watch_hint().into());
            cx.notify();
        }
    }

    pub(in crate::workspace) fn show_watch(
        &mut self,
        text: SharedString,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_find(w, cx);
        if let Some(find) = &self.find {
            find.input
                .update(cx, |field, cx| field.set_value(text, w, cx));
        }
        self.step_find(true, w, cx);
    }

    fn step_find(&mut self, previous: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.find else { return };
        let input = bar.input.clone();
        let query = input.read(cx).value();
        let Some(screen) = self.current().map(|tab| tab.screen.clone()) else {
            return;
        };
        let Some(bar) = &mut self.find else { return };
        bar.result = if query.is_empty() {
            Status::Idle
        } else if query.chars().take(1025).count() > 1024 {
            Status::TooLong
        } else {
            let (index, count) =
                screen.with(|screen| screen.find_cached(&query, previous, &mut bar.search));
            Status::Matches(index, count)
        };
        input.update(cx, |input, cx| input.focus(w, cx));
        cx.notify();
    }

    pub(super) fn close_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.focus.focus(w, cx);
        cx.notify();
    }
}
