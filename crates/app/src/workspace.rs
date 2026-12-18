mod connect;
mod files;
mod terminal;
#[cfg(test)]
mod tests;
mod updater;
use crate::updates;
use gpui_kit::{
    component::{
        Disableable, Icon, IconName, Sizable,
        button::*,
        input::{Input, InputState},
    },
    prelude::*,
    *,
};
use rusterm_session::{Event, FileAction, Profile, Profiles, Session, Target};
use rusterm_terminal::{Input as TerminalInput, Screen};
use std::time::Duration;
use tokio::runtime::Handle;

const PANEL: u32 = 0x161b26;
const BORDER: u32 = 0x293142;
const INK: u32 = 0xe0e7f2;
const MUTED: u32 = 0x9caec6;
const ACCENT: u32 = 0x72e2bf;
const ERROR: u32 = 0xff9c9c;

fn icon(id: impl Into<ElementId>, name: IconName, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(name)
        .tooltip(label)
        .accessibility_label(label)
}

fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}
fn muted() -> Div {
    div().text_color(rgb(MUTED)).text_size(px(12.))
}
fn field(
    window: &mut Window,
    cx: &mut Context<Workspace>,
    hint: &'static str,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(hint))
}

struct Tab {
    id: usize,
    profile: Option<Profile>,
    session: Session,
    screen: Screen,
    ready: bool,
    closed: bool,
    error: Option<String>,
    trust: Option<(String, tokio::sync::oneshot::Sender<()>)>,
    files: files::Browser,
}

impl Tab {
    fn label(&self) -> String {
        self.profile
            .as_ref()
            .map(Profile::label)
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    "PowerShell".into()
                } else {
                    "Local".into()
                }
            })
    }
    fn send(&mut self, data: Vec<u8>) {
        if self.ready
            && !data.is_empty()
            && self
                .session
                .input
                .try_send(TerminalInput::Data(data))
                .is_err()
        {
            self.error = Some("Очередь ввода заполнена. Повтори ввод.".into());
        }
    }
}

pub struct Workspace {
    runtime: Handle,
    form: connect::Form,
    profiles: Profiles,
    storage_error: Option<String>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    next_id: usize,
    focus: FocusHandle,
    origin: Point<Pixels>,
    update: updater::Update,
    installed: bool,
}

impl Workspace {
    pub fn new(runtime: Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_profiles(runtime, Profiles::load(), window, cx)
    }

    fn with_profiles(
        runtime: Handle,
        profiles: anyhow::Result<Profiles>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (profiles, storage_error) = match profiles {
            Ok(p) => (p, None),
            Err(error) => (
                Profiles::default(),
                Some(format!("Не удалось прочитать profiles.json. {error}")),
            ),
        };
        let this = Self {
            runtime,
            profiles,
            storage_error,
            form: connect::Form::new(window, cx),
            tabs: vec![],
            active: None,
            next_id: 0,
            focus: cx.focus_handle(),
            origin: point(px(0.), px(0.)),
            update: Default::default(),
            installed: updates::directory().is_ok(),
        };
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| {
                if !this.has_sessions() {
                    return true;
                }
                let answer = window.prompt(
                    PromptLevel::Warning,
                    "Закрыть Rusterm?",
                    Some("Все сеансы и передачи файлов завершатся."),
                    &["Отмена", "Закрыть"],
                    cx,
                );
                cx.spawn(async move |_, cx| {
                    if matches!(answer.await, Ok(1)) {
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
                false
            })
            .unwrap_or(true)
        });
        this.form
            .host
            .update(cx, |input, cx| input.focus(window, cx));
        cx.on_next_frame(window, Self::start_updates);
        this
    }

    fn has_sessions(&self) -> bool {
        self.tabs.iter().any(|t| !t.closed)
    }
    fn current(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active)
    }
    fn current_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| Some(t.id) == self.active)
    }

    fn switch(&mut self, id: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.active = id;
        if id.is_none() {
            self.form
                .host
                .update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn start(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let profile = match &target {
            Target::Local => None,
            Target::Ssh { profile, .. } => Some(profile.clone()),
        };
        let id = self.next_id;
        self.next_id += 1;
        let (session, events) = Session::start(&self.runtime, target);
        self.tabs.push(Tab {
            id,
            profile,
            session,
            screen: Screen::default(),
            ready: false,
            closed: false,
            error: None,
            trust: None,
            files: files::Browser::new(window, cx),
        });
        self.switch(Some(id), window, cx);
        cx.spawn(async move |view, cx| {
            while let Ok(first) = events.recv().await {
                let output = matches!(first, Event::Output(_));
                let exists = view.update(cx, |this, cx| {
                    let Some(tab) = this.tabs.iter_mut().find(|t| t.id == id) else {
                        return false;
                    };
                    let mut redraw = this.active == Some(id);
                    for event in std::iter::once(first)
                        .chain(std::iter::from_fn(|| events.try_recv().ok()).take(31))
                    {
                        redraw |=
                            matches!(event, Event::Closed(_) | Event::Ready | Event::Verify(..));
                        match event {
                            Event::Verify(key, answer) => tab.trust = Some((key, answer)),
                            Event::Ready => {
                                tab.ready = true;
                                if let Some(profile) = &tab.profile
                                    && this.storage_error.is_none()
                                    && let Err(error) = this.profiles.remember(profile.clone())
                                {
                                    tab.error = Some(error.to_string());
                                }
                            }
                            Event::Output(bytes) => {
                                let response = tab.screen.feed(&bytes);
                                tab.send(response);
                            }
                            Event::Files(list) => tab.files.loaded(list),
                            Event::FileError(error) => tab.files.failed(error),
                            Event::Progress(n, total) => tab.files.progress = Some((n, total)),
                            Event::Closed(error) => {
                                tab.closed = true;
                                tab.ready = false;
                                tab.trust = None;
                                tab.error = error;
                                tab.files.visible = false;
                                tab.files.cancel();
                            }
                        }
                    }
                    if redraw {
                        cx.notify();
                    }
                    true
                });
                if !matches!(exists, Ok(true)) {
                    break;
                }
                if output {
                    cx.background_executor()
                        .timer(Duration::from_millis(8))
                        .await;
                }
            }
        })
        .detach();
    }

    fn close(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == id && t.ready) {
            let answer = window.prompt(
                PromptLevel::Warning,
                "Завершить сеанс?",
                self.tabs
                    .iter()
                    .find(|t| t.id == id && t.files.transferring())
                    .map(|_| "Текущая передача файлов будет прервана."),
                &["Отмена", "Завершить"],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if matches!(answer.await, Ok(1)) {
                    let _ = view.update_in(cx, |this, w, cx| this.remove(id, w, cx));
                }
            })
            .detach();
        } else {
            self.remove(id, window, cx);
        }
    }

    fn remove(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(i);
        if self.active == Some(id) {
            let next = self.tabs.get(i).or_else(|| self.tabs.last()).map(|t| t.id);
            self.switch(next, w, cx);
        }
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = row().id("tabs").flex_1().min_w_0().overflow_x_scroll();
        for tab in &self.tabs {
            let id = tab.id;
            let active = self.active == Some(id);
            let name = tab.label();
            let short = if name.chars().count() > 23 {
                format!("{}…", name.chars().take(22).collect::<String>())
            } else {
                name.clone()
            };
            tabs = tabs.child(
                row()
                    .gap_0()
                    .flex_shrink_0()
                    .rounded_md()
                    .when(active, |r| r.bg(rgb(0x29354a)))
                    .child(
                        Button::new(("tab", id))
                            .ghost()
                            .small()
                            .label(short)
                            .tooltip(name)
                            .aria_selected(active)
                            .icon(if tab.closed {
                                IconName::CircleX
                            } else if tab.ready {
                                IconName::SquareTerminal
                            } else {
                                IconName::Loader
                            })
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.switch(Some(id), w, cx)),
                            ),
                    )
                    .child(
                        icon(("close", id), IconName::Close, "Закрыть вкладку")
                            .on_click(cx.listener(move |this, _, w, cx| this.close(id, w, cx))),
                    ),
            );
        }
        row()
            .h(px(48.))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(BORDER))
            .px_3()
            .child(
                row()
                    .mr_2()
                    .child(Icon::new(IconName::SquareTerminal).text_color(rgb(ACCENT)))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Rusterm")),
            )
            .child(tabs)
            .child(
                Button::new("local")
                    .ghost()
                    .small()
                    .label("Локальный")
                    .on_click(cx.listener(|this, _, w, cx| this.start(Target::Local, w, cx))),
            )
            .child(
                Button::new("new")
                    .primary()
                    .small()
                    .icon(IconName::Plus)
                    .label("SSH")
                    .tooltip("Новое подключение · Ctrl+Shift+T")
                    .on_click(cx.listener(|this, _, w, cx| this.switch(None, w, cx))),
            )
    }

    fn shortcuts(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if k.modifiers.control && k.modifiers.shift && k.key == "t" {
            self.switch(None, w, cx);
        } else if k.modifiers.control
            && k.modifiers.shift
            && k.key == "w"
            && let Some(id) = self.active
        {
            self.close(id, w, cx);
        } else if k.modifiers.control && k.key == "tab" && !self.tabs.is_empty() {
            let n = self.tabs.len();
            let i = self
                .tabs
                .iter()
                .position(|t| Some(t.id) == self.active)
                .map_or(0, |i| {
                    if k.modifiers.shift {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    }
                });
            self.switch(Some(self.tabs[i].id), w, cx);
        } else if k.key == "escape"
            && let Some(tab) = self.current()
            && !tab.closed
            && !tab.ready
        {
            self.remove(tab.id, w, cx);
        } else if k.key == "escape" && self.active.is_none() && !self.tabs.is_empty() {
            self.switch(self.tabs.last().map(|t| t.id), w, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.current() {
            None => self.connect_page(window, cx).into_any_element(),
            Some(tab) if tab.trust.is_some() => self.verify_page(tab, cx).into_any_element(),
            Some(tab) if !tab.ready && !tab.closed => column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .track_focus(&self.focus)
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .child(format!("Подключение к {}", tab.label())),
                )
                .child(Button::new("cancel").label("Отмена").on_click(cx.listener(
                    |this, _, w, cx| {
                        if let Some(id) = this.active {
                            this.remove(id, w, cx);
                        }
                    },
                )))
                .into_any_element(),
            Some(tab) => self.terminal_page(tab, window, cx).into_any_element(),
        };
        column()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x0f141e))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .capture_key_down(cx.listener(Self::shortcuts))
            .child(self.header(cx))
            .child(content)
            .child(self.footer(cx))
    }
}
