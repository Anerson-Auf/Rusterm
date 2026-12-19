use super::*;
use gpui_kit::component::input::InputEvent;
use rusterm_session::Challenge;
use uuid::Uuid;

pub(super) struct Form {
    request: Challenge,
    id: Uuid,
    pub(super) fields: Vec<Entity<InputState>>,
    scroll: ScrollHandle,
    pub(super) focus: bool,
}

impl Form {
    pub(super) fn new(request: Challenge) -> Self {
        Self {
            request,
            id: Uuid::new_v4(),
            fields: vec![],
            scroll: ScrollHandle::new(),
            focus: true,
        }
    }
}

#[cfg(test)]
mod tests;

impl Workspace {
    pub(super) fn prepare_challenge(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.current_mut().and_then(|tab| tab.challenge.as_mut()) else {
            return;
        };
        if !std::mem::take(&mut form.focus) {
            return;
        }
        let id = form.id;
        if form.fields.is_empty() {
            for (index, prompt) in form.request.prompts().iter().enumerate() {
                let input = cx.new(|cx| {
                    InputState::new(w, cx)
                        .masked(!prompt.echo)
                        .validate(|value, _| {
                            value.len() <= 4096 && !value.chars().any(char::is_control)
                        })
                });
                cx.subscribe_in(&input, w, move |this, _, event: &InputEvent, w, cx| {
                    if !matches!(event, InputEvent::PressEnter { .. }) {
                        return;
                    }
                    if let Some(current) = this
                        .current()
                        .and_then(|t| t.challenge.as_ref())
                        .filter(|f| f.id == id)
                    {
                        if let Some(next) = current.fields.get(index + 1) {
                            current.scroll.scroll_to_item(index + 2);
                            next.update(cx, |input, cx| input.focus(w, cx));
                            cx.notify();
                        } else {
                            this.answer(id, true, w, cx);
                        }
                    }
                })
                .detach();
                form.fields.push(input);
            }
        }
        if let Some(first) = form.fields.first() {
            first.update(cx, |input, cx| input.focus(w, cx));
        } else {
            self.focus.focus(w, cx);
        }
    }

    fn answer(&mut self, id: Uuid, send: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        if tab.challenge.as_ref().is_none_or(|form| form.id != id)
            || !matches!(tab.state, SessionState::Authenticating)
        {
            return;
        }
        let tab_id = tab.id;
        if !send {
            self.cancel(tab_id, w, cx);
            return;
        }
        let form = tab.challenge.take().unwrap();
        let answers = form
            .fields
            .iter()
            .map(|field| field.read(cx).value().to_string())
            .collect();
        // A timeout or disconnect closes the one-shot channel and reports its own state.
        let _ = form.request.respond(answers);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn challenge_page(&self, tab: &Tab, cx: &Context<Self>) -> impl IntoElement + use<> {
        let form = tab.challenge.as_ref().unwrap();
        let id = form.id;
        let request = &form.request;
        let profile = tab.profile.as_ref().unwrap();
        let card =
            column()
                .w(px(500.))
                .max_w_full()
                .max_h_full()
                .p_4()
                .gap_3()
                .bg(rgb(colors(cx).palette.panel))
                .border_1()
                .border_color(rgb(colors(cx).border))
                .rounded_xl()
                .child(
                    column()
                        .flex_shrink_0()
                        .gap_1()
                        .child(muted(cx).child(tr::interactive_login()))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(colors(cx).palette.accent))
                                .child(format!("{}@{}", profile.user, profile.endpoint())),
                        ),
                )
                .child(
                    column()
                        .id(("login-prompts", tab.id))
                        .track_scroll(&form.scroll)
                        .overflow_y_scroll()
                        .gap_3()
                        .child(
                            column()
                                .flex_shrink_0()
                                .gap_1()
                                .when(!request.name().is_empty(), |d| {
                                    d.child(div().child(request.name().to_owned()))
                                })
                                .when(!request.instructions().is_empty(), |d| {
                                    d.child(muted(cx).child(request.instructions().to_owned()))
                                }),
                        )
                        .children(form.fields.iter().zip(request.prompts()).enumerate().map(
                            |(index, (input, prompt))| {
                                column()
                                    .flex_shrink_0()
                                    .gap_1()
                                    .child(div().child(prompt.prompt.clone()))
                                    .child(Input::new(input).id(("answer", index)).aria_label(
                                        format!("{}, {}", tr::login_response(), prompt.prompt),
                                    ))
                            },
                        )),
                )
                .child(
                    row()
                        .flex_shrink_0()
                        .justify_end()
                        .child(Button::new("login-cancel").label(tr::cancel()).on_click(
                            cx.listener(move |this, _, w, cx| this.answer(id, false, w, cx)),
                        ))
                        .child(
                            Button::new("login-continue")
                                .primary()
                                .label(tr::login_continue())
                                .on_click(
                                    cx.listener(move |this, _, w, cx| this.answer(id, true, w, cx)),
                                ),
                        ),
                );
        column()
            .track_focus(&self.focus)
            .flex_1()
            .items_center()
            .justify_center()
            .p_3()
            .child(card)
    }
}
