use super::*;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use rusterm_session::{InputError, SessionId};

const MAX_BYTES: usize = 1024 * 1024;

pub(super) struct Preview {
    pub session: SessionId,
    target: String,
    display: Entity<TextareaState>,
    mode: Mode,
    plain: bool,
    size: String,
    error: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Mode {
    bracketed: bool,
    shell: bool,
}

impl Mode {
    fn read(screen: &Screen, serial: bool) -> Self {
        Self {
            bracketed: screen.bracketed_paste(),
            shell: !serial && !screen.alternate_screen(),
        }
    }

    fn content(self, text: &str) -> &str {
        if self.shell {
            text.trim_end_matches(['\n', '\r'])
        } else {
            text
        }
    }
}

fn size_label(text: &str) -> String {
    tr::paste_size(text.lines().count(), text.len())
}

fn enqueue(tab: &Tab, screen: &mut Screen, text: &str, plain: bool) -> Result<(), &'static str> {
    let bytes = if plain {
        screen.paste_plain(text)
    } else {
        screen.paste(text)
    };
    tab.session.try_paste(bytes).map_err(|error| match error {
        InputError::Full => tr::paste_busy(),
        InputError::Closed => tr::input_stopped(),
    })?;
    screen.bottom();
    Ok(())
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
        let mode = tab
            .screen
            .with(|s| Mode::read(s, tab.session.serial.is_some()));
        let size = size_label(&text);
        let display = cx.new(|cx| TextareaState::new(w, cx).default_value(text));
        cx.subscribe(&display, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(paste) = &mut this.paste
                && paste.display == field
            {
                paste.size = size_label(&field.read(cx).value());
                paste.error = None;
                cx.notify();
            }
        })
        .detach();
        display.update(cx, |field, cx| field.focus(w, cx));
        Self {
            session: tab.session.id,
            target: tab.profile.as_ref().map_or_else(
                || tab.label(),
                |p| format!("{}@{} (#{})", p.user, p.endpoint(), tab.id),
            ),
            display,
            mode,
            plain: false,
            size,
            error: None,
        }
    }

    fn submit(&mut self, tab: &Tab, cx: &App) -> Result<(), &'static str> {
        let value = self.display.read(cx).value();
        prepare(&value)?;
        let serial = tab.session.serial.is_some();
        tab.screen.with(|screen| {
            let mode = Mode::read(screen, serial);
            if mode != self.mode {
                self.mode = mode;
                self.plain = false;
                return Err(tr::paste_changed());
            }
            let text = mode.content(&value);
            if !text.is_empty() {
                enqueue(tab, screen, text, self.plain)?;
            }
            Ok(())
        })
    }

    pub fn render(&self, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        column()
            .flex_1()
            .gap_3()
            .p_4()
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(tr::paste_to(&self.target)),
                    )
                    .child(muted(cx).child(self.size.clone())),
            )
            .child(
                muted(cx)
                    .child(if self.mode.bracketed && !self.plain {
                        tr::paste_bracketed()
                    } else {
                        tr::paste_warning()
                    })
                    .when(self.mode.shell, |d| d.child(" ").child(tr::paste_trim())),
            )
            .child(
                Textarea::new(&self.display)
                    .font_family("Consolas")
                    .accessibility_id("paste-content")
                    .aria_label(tr::paste_content())
                    .flex_1()
                    .min_h_0()
                    .w_full(),
            )
            .when_some(self.error, |d, error| {
                d.child(muted(cx).text_color(rgb(colors(cx).error)).child(error))
            })
            .child(
                row()
                    .flex_shrink_0()
                    .flex_wrap()
                    .when(self.mode.bracketed, |r| {
                        r.child(
                            Button::new("paste-plain")
                                .small()
                                .ghost()
                                .aria_selected(self.plain)
                                .icon(if self.plain {
                                    IconName::CircleCheck
                                } else {
                                    IconName::Square
                                })
                                .label(tr::paste_plain())
                                .on_click(cx.listener(|this, _, w, cx| {
                                    if let Some(paste) = &mut this.paste {
                                        paste.plain = !paste.plain;
                                        paste.display.update(cx, |field, cx| field.focus(w, cx));
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .child(div().flex_1())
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
                            .label(format!("{}  Ctrl+Enter", tr::paste_action()))
                            .on_click(cx.listener(|this, _, w, cx| this.finish_paste(true, w, cx))),
                    ),
            )
    }
}

impl Workspace {
    pub(super) fn paste_text(
        &mut self,
        text: String,
        edit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.current_mut().filter(|tab| tab.shell_ready()) else {
            return;
        };
        match prepare(&text) {
            Err(message) => tab.error = Some(message.into()),
            Ok(review) if edit || review || text.len() >= 256 => {
                self.paste = Some(Preview::new(tab, text, w, cx));
            }
            Ok(_) if !text.is_empty() => {
                if let Err(error) = tab.screen.with(|screen| enqueue(tab, screen, &text, false)) {
                    let mut paste = Preview::new(tab, text, w, cx);
                    paste.error = Some(error);
                    self.paste = Some(paste);
                }
            }
            Ok(_) => {}
        }
    }

    pub(super) fn finish_paste(&mut self, confirmed: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut paste) = self.paste.take()
            && confirmed
            && let Some(tab) = self.current()
            && tab.shell_ready()
            && paste.session == tab.session.id
            && let Err(error) = paste.submit(tab, cx)
        {
            paste.error = Some(error);
            paste.display.update(cx, |field, cx| field.focus(w, cx));
            self.paste = Some(paste);
            cx.notify();
            return;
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
