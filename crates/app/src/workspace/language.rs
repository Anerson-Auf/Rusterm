use super::*;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tr::{Language, Preference};

#[derive(Default)]
pub(crate) struct Picker {
    selection: Preference,
    path: Option<PathBuf>,
    pub(super) open: bool,
    saving: bool,
    error: Option<String>,
}

impl Picker {
    pub(super) fn for_window(&self) -> Self {
        Self {
            path: self.path.clone(),
            selection: self.selection,
            ..Default::default()
        }
    }
    pub(crate) fn load() -> Self {
        let path = dirs::config_local_dir().map(|base| base.join("Rusterm").join("language"));
        let selection = path
            .as_deref()
            .and_then(read_preference)
            .unwrap_or_default();
        selection.resolve().activate();
        Self {
            selection,
            path,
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

fn save_preference(path: &Path, preference: Preference) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!(tr::config_missing()))?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(preference.code().as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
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

    fn refresh_text(&mut self, choice: Preference, w: &mut Window, cx: &mut Context<Self>) {
        self.language.selection = choice;
        self.form.refresh_language(w, cx);
        if let Some(find) = &self.find {
            find.refresh_language(w, cx);
        }
        self.equipment.refresh_language(w, cx);
        for tab in &mut self.tabs {
            tab.files.refresh_language(w, cx);
            if tab.error.is_some()
                && let Some(message) = tab.state.message()
            {
                tab.error = Some(message.into());
            }
        }
    }

    fn choose_language(&mut self, choice: Preference, w: &mut Window, cx: &mut Context<Self>) {
        if self.language.saving {
            return;
        }
        let Some(path) = self.language.path.clone() else {
            self.language.error = Some(tr::config_missing().into());
            cx.notify();
            return;
        };
        self.language.error = None;
        self.language.saving = true;
        cx.notify();
        let write = cx.background_executor().spawn(async move {
            save_preference(&path, choice)?;
            Ok::<_, anyhow::Error>(choice.resolve())
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = write.await;
            let _ = view.update_in(cx, |this, w, cx| {
                this.language.saving = false;
                match result {
                    Ok(language) => {
                        this.language.open = false;
                        language.activate();
                        gpui_kit::component::set_locale(language.code());
                        this.refresh_text(choice, w, cx);
                        for peer in this.windows.others() {
                            peer.update(cx, |other, w, cx| {
                                other.refresh_text(choice, w, cx);
                                cx.notify();
                            });
                        }
                        cx.refresh_windows();
                    }
                    Err(error) => {
                        this.language.open = true;
                        this.language.error = Some(tr::save_language(error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
