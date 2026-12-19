use super::*;
use rusterm_session::SessionId;
use std::io::Read;
use tokio_util::bytes::Bytes;

pub(super) mod watch;

const LIMIT: u64 = 64 * 1024;

struct Step {
    command: String,
    wait: String,
    seconds: u64,
}

fn literal(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max &&
    !value.chars().any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
}

fn parse(bytes: &[u8]) -> Option<Vec<Step>> {
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let list = data.as_array()?;
    if !(1..=32).contains(&list.len()) {
        return None;
    }
    list.iter()
        .map(|row| {
            let fields = row.as_object()?;
            if fields
                .keys()
                .any(|k| !matches!(k.as_str(), "command" | "wait_for" | "timeout_seconds"))
            {
                return None;
            }
            let command = fields.get("command")?.as_str()?;
            let wait = fields.get("wait_for")?.as_str()?;
            let seconds = fields
                .get("timeout_seconds")
                .map_or(Some(30), |v| v.as_u64())?;
            (literal(command, 2048) && literal(wait, 256) && (1..=300).contains(&seconds)).then(
                || Step {
                    command: command.into(),
                    wait: wait.into(),
                    seconds,
                },
            )
        })
        .collect()
}

fn load(path: &std::path::Path) -> Option<Vec<Step>> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    parse(&bytes)
}

// Keep the matched prefix across SSH packets, including split UTF-8 bytes.
struct Matcher {
    pattern: Vec<u8>,
    fallback: Vec<usize>,
    matched: usize,
}

impl Matcher {
    fn new(text: &str) -> Self {
        let pattern = text.as_bytes().to_vec();
        let mut fallback = vec![0; pattern.len()];
        for i in 1..pattern.len() {
            let mut j = fallback[i - 1];
            while j > 0 && pattern[i] != pattern[j] {
                j = fallback[j - 1];
            }
            fallback[i] = j + usize::from(pattern[i] == pattern[j]);
        }
        Self {
            pattern,
            fallback,
            matched: 0,
        }
    }

    fn feed(&mut self, data: &[u8]) -> bool {
        for &byte in data {
            while self.matched > 0 && self.pattern[self.matched] != byte {
                self.matched = self.fallback[self.matched - 1];
            }
            if self.pattern[self.matched] == byte {
                self.matched += 1;
                if self.matched == self.pattern.len() {
                    self.matched = self.fallback[self.matched - 1];
                    return true;
                }
            }
        }
        false
    }
}

enum Phase {
    Review,
    Waiting {
        matcher: Matcher,
        _timeout: Task<()>,
    },
    TimedOut,
    Done,
}

pub(super) struct Run {
    steps: Vec<Step>,
    index: usize,
    phase: Phase,
}

impl Run {
    pub(super) fn output(&mut self, packets: &[Bytes]) {
        if let Phase::Waiting { matcher, .. } = &mut self.phase
            && packets.iter().any(|p| matcher.feed(p))
        {
            self.index += 1;
            self.phase = if self.index == self.steps.len() {
                Phase::Done
            } else {
                Phase::Review
            };
        }
    }
}

impl Workspace {
    pub(super) fn load_steps(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self
            .current()
            .filter(|t| t.shell_ready() && t.steps.is_none())
        else {
            return;
        };
        let session = tab.session.id;
        let selection = connect::pick_path(false, cx);
        cx.spawn(async move |view, cx| {
            let Some(path) = selection.await else { return };
            let steps = cx
                .background_executor()
                .spawn(async move { load(&path) })
                .await;
            let _ = view.update(cx, |v, cx| {
                let Some(tab) = v
                    .current_mut()
                    .filter(|t| t.session.id == session && t.shell_ready() && t.steps.is_none())
                else {
                    return;
                };
                match steps {
                    Some(steps) => {
                        tab.steps = Some(Run {
                            steps,
                            index: 0,
                            phase: Phase::Review,
                        })
                    }
                    None => tab.error = Some(tr::steps_invalid().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn send_step(&mut self, session: SessionId, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| {
            t.session.id == session && t.shell_ready() && t.files.layout != files::Layout::Files
        }) else {
            return;
        };
        let Some(run) = tab
            .steps
            .as_mut()
            .filter(|r| r.index == index && matches!(r.phase, Phase::Review))
        else {
            return;
        };
        let step = &run.steps[index];
        let mut bytes = step.command.as_bytes().to_vec();
        bytes.push(b'\r');
        if tab.session.write(bytes).is_err() {
            tab.steps = None;
            tab.error = Some(tr::input_stopped().into());
            cx.notify();
            return;
        }
        let seconds = step.seconds;
        let route = tab.route.clone();
        let timeout = cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(seconds))
                .await;
            let (view, _) = route.owner();
            let _ = view.update(cx, |v, cx| {
                if let Some(run) = v
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == session)
                    .and_then(|t| t.steps.as_mut())
                    && run.index == index
                    && matches!(run.phase, Phase::Waiting { .. })
                {
                    run.phase = Phase::TimedOut;
                    cx.notify();
                }
            });
        });
        run.phase = Phase::Waiting {
            matcher: Matcher::new(&step.wait),
            _timeout: timeout,
        };
        cx.notify();
    }

    pub(super) fn steps_bar(&self, tab: &Tab, cx: &Context<Self>) -> Option<Div> {
        let run = tab.steps.as_ref()?;
        let index = run.index;
        let session = tab.session.id;
        let title = match run.phase {
            Phase::Review => tr::steps_review(index + 1, run.steps.len()),
            Phase::Waiting { .. } => tr::steps_waiting().into(),
            Phase::TimedOut => tr::steps_timeout().into(),
            Phase::Done => tr::steps_complete().into(),
        };
        let mut bar = column()
            .flex_shrink_0()
            .gap_1()
            .px_3()
            .py_2()
            .bg(rgb(colors(cx).palette.panel));
        if let Some(step) = run.steps.get(index) {
            bar = bar
                .child(
                    div().id("step-command").overflow_x_scroll().child(
                        div()
                            .font_family("Consolas")
                            .whitespace_nowrap()
                            .child(step.command.clone()),
                    ),
                )
                .child(
                    muted(cx)
                        .truncate()
                        .child(tr::steps_expected(&step.wait, step.seconds)),
                );
        }
        Some(
            bar.child(
                row()
                    .gap_2()
                    .child(div().min_w_0().flex_1().child(title))
                    .child(
                        Button::new("step-cancel")
                            .small()
                            .label(if matches!(run.phase, Phase::Done) {
                                tr::close()
                            } else {
                                tr::cancel()
                            })
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(t) = v.current_mut().filter(|t| t.session.id == session)
                                {
                                    t.steps = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .when(matches!(run.phase, Phase::Review), |r| {
                        r.child(
                            Button::new("step-send")
                                .small()
                                .primary()
                                .label(tr::steps_send())
                                .on_click(
                                    cx.listener(move |v, _, _, cx| v.send_step(session, index, cx)),
                                ),
                        )
                    }),
            ),
        )
    }
}

#[cfg(test)]
mod tests;
