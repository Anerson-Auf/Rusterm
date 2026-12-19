use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};
use rusterm_session::SessionId;

const MAX_BYTES: usize = 1024 * 1024;

pub(super) struct Preview {
    pub session: SessionId,
    target: String,
    text: String,
    display: Entity<TextareaState>,
}

fn prepare(text: &str) -> Result<bool, &'static str> {
    if text.len() > MAX_BYTES {
        return Err(tr::paste_limit());
    }
    let mut review = false;
    for c in text.chars() {
        match c {
            '\r' | '\n' | '\t' => review = true,
            '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => return Err(tr::paste_control()),
            _ if c.is_control() => return Err(tr::paste_control()),
            _ => {}
        }
    }
    Ok(review)
}

impl Preview {
    pub(super) fn new(
        tab: &Tab,
        text: String,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let preview = text.replace('\t', "⇥").replace('\n', "↵\n");
        let display = cx.new(|cx| TextareaState::new(w, cx).default_value(preview));
        Self {
            session: tab.session.id,
            target: tab.profile.as_ref().map_or_else(
                || tab.label(),
                |p| format!("{}@{} (#{})", p.user, p.endpoint(), tab.id),
            ),
            text,
            display,
        }
    }

    pub fn render(&self, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        column()
            .flex_1()
            .gap_3()
            .p_4()
            .child(div().truncate().child(tr::paste_to(&self.target)))
            .child(muted(cx).child(tr::paste_warning()))
            .child(
                Textarea::new(&self.display)
                    .readonly(true)
                    .accessibility_id("paste-content")
                    .aria_label(tr::paste_content())
                    .flex_1()
                    .min_h_0()
                    .w_full(),
            )
            .child(
                row()
                    .child(muted(cx).flex_1().min_w_0().child(tr::paste_marks()))
                    .child(
                        Button::new("paste-cancel")
                            .small()
                            .label(tr::cancel())
                            .on_click(
                                cx.listener(|this, _, w, cx| this.finish_paste(false, w, cx)),
                            ),
                    )
                    .child(
                        Button::new("paste-confirm")
                            .small()
                            .primary()
                            .label(tr::paste_action())
                            .on_click(cx.listener(|this, _, w, cx| this.finish_paste(true, w, cx))),
                    ),
            )
    }
}

impl Workspace {
    pub(super) fn paste_text(&mut self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|tab| tab.state.ready()) else {
            return;
        };
        match prepare(&text) {
            Err(message) => tab.error = Some(message.into()),
            Ok(true) => self.paste = Some(Preview::new(tab, text, w, cx)),
            Ok(false) if !text.is_empty() => {
                tab.send(tab.screen.paste(&text));
            }
            Ok(false) => {}
        }
    }

    pub(super) fn finish_paste(&mut self, confirmed: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(paste) = self.paste.take()
            && confirmed
            && let Some(tab) = self.current_mut()
            && tab.state.ready()
            && paste.session == tab.session.id
        {
            tab.send(tab.screen.paste(&paste.text));
        }
        self.focus.focus(w, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_BYTES, prepare};

    #[test]
    fn line_endings_and_tabs_always_need_review() {
        for text in ["cmd\n", "a\r\nb", "\r", "\na", "a\tb"] {
            assert_eq!(prepare(text), Ok(true));
        }
        assert_eq!(prepare("привет 👋"), Ok(false));
        assert_eq!(prepare(&"a".repeat(MAX_BYTES)), Ok(false));
        for text in [
            "\x1b[201~",
            "\0",
            "a\u{9b}b",
            "\x08",
            "\u{202e}",
            "\u{200e}",
        ] {
            assert!(prepare(text).is_err());
        }
        assert!(prepare(&"я".repeat(MAX_BYTES / 2 + 1)).is_err());
    }
}
