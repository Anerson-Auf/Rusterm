use super::*;
use similar::{ChangeTag, TextDiff};

pub(super) enum Source {
    Draft(SharedString),
    Local(std::path::PathBuf, Entry),
}

impl Source {
    pub(super) fn compare(self, server: &str, ending: &'static str) -> anyhow::Result<Comparison> {
        match self {
            Self::Draft(text) => Ok(Comparison::new(server, &text, ending)),
            Self::Local(directory, item) => {
                let text = rusterm_sftp_engine::editor::read_local_text(&directory, &item)?;
                let mut diff = Comparison::new(server, &text, ending);
                diff.local = Some(item.name);
                Ok(diff)
            }
        }
    }
}

struct Line {
    old: u32,
    new: u32,
    end: u32,
}

pub(super) struct Comparison {
    lines: Vec<Line>,
    text: String,
    pub(super) first: Option<usize>,
    ending: &'static str,
    pub(super) local: Option<String>,
}

impl Comparison {
    pub fn new(server: &str, draft: &str, ending: &'static str) -> Self {
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(180))
            .diff_lines(server, draft);
        let mut lines = Vec::new();
        let mut text = String::with_capacity(server.len() + draft.len());
        let mut first = None;
        // Byte offsets share the storage for unchanged lines. Zero denotes a
        // missing line number on the other side of a deletion or insertion.
        for change in diff.iter_all_changes() {
            if change.tag() != ChangeTag::Equal && first.is_none() {
                first = Some(lines.len());
            }
            text.push_str(change.value());
            lines.push(Line {
                old: change.old_index().map_or(0, |i| i as u32 + 1),
                new: change.new_index().map_or(0, |i| i as u32 + 1),
                end: text.len() as u32,
            });
        }
        Self {
            lines,
            text,
            first,
            ending,
            local: None,
        }
    }

    pub(super) fn line(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.lines[i - 1].end };
        &self.text[start as usize..self.lines[i].end as usize]
    }

    fn row(&self, i: usize, cx: &App) -> Div {
        let line = &self.lines[i];
        let (mark, color) = if line.old == 0 {
            ("+", colors(cx).success)
        } else if line.new == 0 {
            ("-", colors(cx).error)
        } else {
            (" ", colors(cx).muted)
        };
        let number = |n: u32| if n == 0 { String::new() } else { n.to_string() };
        let content = self.line(i);
        row()
            .h(px(24.))
            .w_full()
            .text_size(px(13.))
            .font_family("Consolas")
            .child(
                div()
                    .w(px(52.))
                    .text_right()
                    .text_color(rgb(colors(cx).muted))
                    .child(number(line.old)),
            )
            .child(
                div()
                    .w(px(52.))
                    .text_right()
                    .text_color(rgb(colors(cx).muted))
                    .child(number(line.new)),
            )
            .child(div().text_color(rgb(color)).child(mark))
            .child(
                div()
                    .id(("line", i))
                    .min_w_0()
                    .flex_1()
                    .overflow_x_scroll()
                    .child(
                        row()
                            .w_auto()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .child(content.trim_end_matches('\n').to_owned()),
                            )
                            .when(!content.ends_with('\n'), |r| {
                                r.child(muted(cx).child(tr::text_no_newline()))
                            }),
                    ),
            )
    }
}

impl Workspace {
    pub(super) fn compare_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self
            .text_editor
            .as_ref()
            .filter(|p| p.mode == Mode::Editing && !p.busy)
        else {
            return;
        };
        if let Some(doc) = panel.original.clone() {
            let draft = panel.field.read(cx).value();
            self.send_edit(Edit::Reload(doc), Some(Source::Draft(draft)), w, cx);
        }
    }

    pub(super) fn compare_local(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current() else { return };
        let files = &tab.files;
        let Some(panel) = self
            .text_editor
            .as_ref()
            .filter(|p| p.session == tab.session.id && p.mode == Mode::Editing && !p.busy)
        else {
            return;
        };
        if files.selected_local.len() != 1 {
            return;
        }
        let (Some(directory), Some(name), Some(doc)) = (
            &files.local.path,
            files.selected_local.first(),
            panel.original.clone(),
        ) else {
            return;
        };
        let Some(item) = files
            .local
            .entries
            .iter()
            .find(|e| !e.directory && &e.name == name)
        else {
            return;
        };
        let source = Source::Local(directory.clone(), item.clone());
        self.send_edit(Edit::Reload(doc), Some(source), w, cx);
    }

    pub(super) fn comparison_view(
        &self,
        comparison: &Comparison,
        scroll: &UniformListScrollHandle,
        cx: &Context<Self>,
    ) -> Div {
        let view = cx.entity();
        let n = comparison.lines.len();
        column()
            .min_h_0()
            .flex_1()
            .gap_1()
            .child(
                row()
                    .flex_wrap()
                    .child(muted(cx).child(format!(
                        "{}   {}",
                        if comparison.local.is_some() {
                            tr::text_pair_key()
                        } else {
                            tr::text_diff_key()
                        },
                        comparison.ending
                    )))
                    .child(div().flex_1())
                    .child(
                        Button::new("compare-back")
                            .small()
                            .label(tr::back())
                            .on_click(
                                cx.listener(|this, _, w, cx| this.text_mode(Mode::Editing, w, cx)),
                            ),
                    ),
            )
            .when_some(comparison.local.clone(), |d, name| {
                d.child(muted(cx).truncate().child(name))
            })
            .when(comparison.first.is_none(), |d| {
                d.child(muted(cx).child(tr::text_identical()))
            })
            .child(
                uniform_list("text-diff", n, move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(diff) = this.text_editor.as_ref().and_then(|p| p.diff.as_ref())
                        else {
                            return vec![];
                        };
                        range
                            .filter(|&i| i < diff.lines.len())
                            .map(|i| diff.row(i, cx))
                            .collect()
                    })
                })
                .track_scroll(scroll)
                .min_h_0()
                .flex_1(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Comparison;
    #[test]
    fn inserted_lines_do_not_shift_the_rest_of_a_large_file() {
        let text = "a\n".repeat(98_000);
        let new = format!("first\n{text}last");
        let diff = Comparison::new(&text, &new, "LF");
        assert_eq!(diff.first, Some(0));
        assert_eq!(diff.lines.len(), 98_002);
        assert_eq!(diff.line(0), "first\n");
        assert_eq!(
            (diff.lines[98000].old, diff.lines[98000].new),
            (98000, 98001)
        );
        assert_eq!(diff.line(98001), "last");
        let eol = Comparison::new("one\n", "one", "LF");
        assert_eq!(eol.lines.len(), 2);
        assert_eq!(eol.line(0), "one\n");
        assert_eq!(eol.line(1), "one");
    }
}
