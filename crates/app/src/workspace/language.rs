use super::*;
use std::io::Read;
use std::path::Path;
use tr::{Language, Preference};

#[derive(Default)]
pub(crate) struct Picker {
    pub(super) selection: Preference,
    pub(super) open: bool,
    saving: bool,
    error: Option<String>,
}

impl Picker {
    pub(super) fn for_window(&self) -> Self {
        Self {
            selection: self.selection,
            ..Default::default()
        }
    }
    pub(crate) fn legacy() -> Preference {
        let path = dirs::config_local_dir().map(|base| base.join("Rusterm").join("language"));
        path.as_deref()
            .and_then(read_preference)
            .unwrap_or_default()
    }

    pub(crate) fn new(selection: Preference) -> Self {
        selection.resolve().activate();
        Self {
            selection,
            ..Self::default()
        }
    }
}

fn read_preference(path: &Path) -> Option<Preference> {
    let mut tag = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(17)
        .read_to_string(&mut tag)
        .ok()?;
    (tag.len() <= 16).then(|| Preference::parse(&tag))
}

impl Workspace {
    pub(super) fn language_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        Button::new("language")
            .ghost()
            .small()
            .icon(IconName::Globe)
            .label(match Language::current() {
                Language::English => "EN",
                Language::Russian => "RU",
            })
            .tooltip(tr::switch_language())
            .accessibility_label(tr::switch_language())
            .aria_selected(self.language.open)
            .on_click(cx.listener(|this, _, _, cx| {
                this.language.open = !this.language.open;
                cx.notify();
            }))
    }

    pub(super) fn language_options(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let picker = &self.language;
        let theme = colors(cx);
        let options = [
            ("lang-system", tr::system(), Preference::System),
            ("lang-en", "English", Preference::Fixed(Language::English)),
            ("lang-ru", "Русский", Preference::Fixed(Language::Russian)),
        ];
        column()
            .flex_shrink_0()
            .bg(rgb(theme.palette.panel))
            .border_b_1()
            .border_color(rgb(theme.border))
            .px_3()
            .py_1()
            .child(
                row()
                    .child(muted(cx).flex_1().child(tr::language()))
                    .children(options.map(|(id, label, choice)| {
                        Button::new(id)
                            .small()
                            .label(label)
                            .aria_selected(choice == picker.selection)
                            .when(choice == picker.selection, |b| b.primary())
                            .disabled(picker.saving)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.choose_language(choice, w, cx)
                            }))
                    }))
                    .child(
                        icon("close-language", IconName::Close, tr::close()).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.language.open = false;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .when_some(picker.error.clone(), |d, error| {
                d.child(muted(cx).text_color(rgb(theme.error)).child(error))
            })
    }

    pub(super) fn refresh_text(
        &mut self,
        choice: Preference,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.language.selection = choice;
        self.form.refresh_language(w, cx);
        self.refresh_command_language(w, cx);
        if let Some(library) = &self.snippets {
            library.refresh_language(w, cx);
        }
        if let Some(editor) = &self.text_editor {
            editor.refresh_language(w, cx);
        }
        if let Some(find) = &self.find {
            find.refresh_language(w, cx);
        }
        self.equipment.refresh_language(w, cx);
        for tab in &mut self.tabs {
            tab.files.refresh_language(w, cx);
            if tab.error.is_some()
                && let Some(message) = tab.state_message(&tab.state)
            {
                tab.error = Some(message);
            }
        }
    }

    fn choose_language(&mut self, choice: Preference, w: &mut Window, cx: &mut Context<Self>) {
        if self.language.saving {
            return;
        }
        self.language.error = None;
        self.language.saving = true;
        let mut next = self.active_settings(cx);
        next.language = choice;
        self.write_settings(next, w, cx, |this, result, _, cx| {
            this.language.saving = false;
            match result {
                Ok(()) => this.language.open = false,
                Err(error) => {
                    this.language.open = true;
                    this.language.error = Some(tr::save_language(error));
                }
            }
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests;
