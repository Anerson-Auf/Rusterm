use super::*;
use rusterm_session::bundle::{Applied, Bundle, Plan};
use std::sync::Arc;
pub(in crate::workspace) mod dav;
mod view;

pub(super) use view::actions;
#[cfg(test)]
mod tests;

pub(super) struct Panel {
    plan: Arc<Plan>,
    choices: Vec<bool>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    remote: Option<dav::Remote>,
    export: bool,
    active: Settings,
}

impl Panel {
    fn new(plan: Plan, active: Settings, export: bool) -> Self {
        Self {
            choices: vec![false; plan.len()],
            plan: Arc::new(plan),
            cursor: 0,
            scroll: Default::default(),
            remote: None,
            export,
            active,
        }
    }

    fn toggle(&mut self, i: usize) {
        if let Some(selected) = self.choices.get_mut(i) {
            self.cursor = i;
            *selected = !*selected;
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn library_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self
            .settings
            .as_mut()
            .filter(|r| !r.busy)
            .and_then(|r| r.library.as_mut())
        else {
            return;
        };
        match event.keystroke.key.as_str() {
            "up" => panel.cursor = panel.cursor.saturating_sub(1),
            "down" => panel.cursor = (panel.cursor + 1).min(panel.plan.len() - 1),
            "space" => panel.toggle(panel.cursor),
            _ => return,
        }
        panel
            .scroll
            .scroll_to_item(panel.cursor, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn load_library(&mut self, export: bool, cx: &mut Context<Self>) {
        let active = self.active_settings(cx);
        let Some(r) = self
            .settings
            .as_mut()
            .filter(|r| !r.busy && r.library.is_none())
        else {
            return;
        };
        r.busy = true;
        r.message = None;
        let selection = (!export).then(|| connect::pick_path(false, cx));
        let snapshot = self.store.bundle(active.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let path = if let Some(select) = selection {
                select.await
            } else {
                None
            };
            let result = if !export && path.is_none() {
                None
            } else {
                let local = snapshot.await;
                Some(
                    cx.background_executor()
                        .spawn(async move {
                            let local =
                                local.map_err(|_| anyhow::anyhow!(tr::store_unavailable()))??;
                            if let Some(path) = path {
                                local.review(Bundle::read(&path)?)
                            } else {
                                Bundle::default().review(local)
                            }
                        })
                        .await,
                )
            };
            let _ = view.update(cx, |v, cx| {
                let Some(r) = v.settings.as_mut() else { return };
                r.busy = false;
                match result {
                    None => {}
                    Some(Err(_)) => r.message = Some(Err(tr::bundle_failed().into())),
                    Some(Ok(plan)) if plan.is_empty() => r.message = Some(Ok(tr::bundle_none())),
                    Some(Ok(plan)) => r.library = Some(Panel::new(plan, active, export)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn send_library(&mut self, cx: &mut Context<Self>) {
        let active = self.active_settings(cx);
        let Some(r) = self.settings.as_mut().filter(|r| !r.busy) else {
            return;
        };
        let Some(p) = r.library.as_mut().filter(|p| p.choices.contains(&true)) else {
            return;
        };
        let plan = p.plan.clone();
        let choices = p.choices.clone();
        r.message = None;
        if !p.export {
            if active != p.active || cx.try_global::<Active>().is_some_and(|p| p.saving) {
                r.message = Some(Err(tr::settings_changed().into()));
            } else if self.store.install(active.clone(), plan, choices) {
                r.busy = true;
                cx.set_global(Active {
                    keys: active.shortcuts,
                    saving: true,
                });
            } else {
                r.message = Some(Err(tr::store_unavailable().into()));
            }
            cx.notify();
            return;
        }
        r.busy = true;
        if let Some(remote) = p.remote.take() {
            self.put_dav(remote, plan, choices, cx);
            return;
        }
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(&dir, Some("rusterm-library.json"));
        cx.notify();
        cx.spawn(async move |view, cx| {
            let out = match path.await {
                Ok(Ok(Some(target))) => Some(
                    cx.background_executor()
                        .spawn(async move { plan.save(&choices, &target) })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Err(anyhow::anyhow!(tr::store_unavailable()))),
            };
            let _ = view.update(cx, |v, cx| {
                if let Some(r) = v.settings.as_mut() {
                    r.busy = false;
                    match out {
                        Some(Ok(())) => {
                            r.library = None;
                            r.message = Some(Ok(tr::bundle_done()));
                        }
                        Some(Err(e)) => {
                            r.message = Some(Err(if e
                                .downcast_ref::<std::io::Error>()
                                .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
                            {
                                tr::server_file_exists()
                            } else {
                                tr::bundle_failed()
                            }
                            .into()))
                        }
                        None => {}
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

pub(in crate::workspace) fn installed(
    peers: &[windows::Peer],
    origin: usize,
    before: Settings,
    result: anyhow::Result<Applied>,
    cx: &mut App,
) {
    cx.global_mut::<Active>().saving = false;
    let mut result = result;
    if let Ok(out) = &mut result
        && let Some(next) = out.settings.take()
    {
        update_windows(peers, &before, next, cx);
    }
    for peer in peers {
        peer.update(cx, |v, _, cx| {
            if let Ok(out) = &result {
                v.show_profiles(out.profiles.snapshot(), cx);
                v.refresh_snippets(out.snippets.clone(), cx);
                v.startup.present = out.startup;
            }
            if peer.number == origin
                && let Some(r) = v.settings.as_mut()
            {
                r.busy = false;
                r.message = Some(if result.is_ok() {
                    r.library = None;
                    Ok(tr::bundle_done())
                } else {
                    Err(tr::bundle_failed().into())
                });
            }
            cx.notify();
        });
    }
}
