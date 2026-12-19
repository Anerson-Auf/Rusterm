use super::*;
use rusterm_session::SessionId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Route(Rc<RefCell<(WeakEntity<Workspace>, usize)>>);

impl Route {
    pub fn new(cx: &Context<Workspace>, id: usize) -> Self {
        Self(Rc::new(RefCell::new((cx.weak_entity(), id))))
    }

    pub fn owner(&self) -> (WeakEntity<Workspace>, usize) {
        self.0.borrow().clone()
    }
}

#[derive(Clone)]
pub(super) struct Peer {
    pub number: usize,
    pub window: AnyWindowHandle,
    pub view: WeakEntity<Workspace>,
}

impl Peer {
    pub fn update<R>(
        &self,
        cx: &mut App,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> Option<R> {
        self.window
            .update(cx, |_, w, cx| {
                self.view.update(cx, |view, cx| f(view, w, cx)).ok()
            })
            .ok()
            .flatten()
    }
}

#[derive(Default)]
struct Group {
    peers: RefCell<Vec<Peer>>,
    last: Cell<usize>,
    opening: Cell<bool>,
}

#[derive(Clone)]
pub(super) struct Windows {
    pub number: usize,
    group: Rc<Group>,
}

impl Windows {
    pub fn first() -> Self {
        Self {
            number: 1,
            group: Rc::new(Group {
                last: Cell::new(1),
                ..Default::default()
            }),
        }
    }

    pub fn register(&self, w: &Window, cx: &Context<Workspace>) {
        self.group.peers.borrow_mut().push(Peer {
            number: self.number,
            window: w.window_handle(),
            view: cx.weak_entity(),
        });
    }

    pub fn retire(&self, cx: &mut App) {
        self.group
            .peers
            .borrow_mut()
            .retain(|p| p.number != self.number);
        cx.refresh_windows();
    }

    pub fn all(&self) -> Vec<Peer> {
        let mut peers = self.group.peers.borrow_mut();
        peers.retain(|p| p.view.upgrade().is_some());
        peers.clone()
    }

    pub fn others(&self) -> Vec<Peer> {
        self.all()
            .into_iter()
            .filter(|p| p.number != self.number)
            .collect()
    }

    pub fn opening(&self) -> bool {
        self.group.opening.get()
    }
    pub fn alone(&self) -> bool {
        !self.opening() && self.group.peers.borrow().len() == 1
    }
}

pub(super) struct Seed {
    pub windows: Windows,
    pub runtime: Handle,
    pub manager: Rc<SessionManager>,
    pub store: store::Store,
    pub profiles: Profiles,
    pub language: language::Picker,
    pub storage_error: Option<String>,
    pub startup_present: bool,
}

impl Workspace {
    pub(super) fn movable(&self) -> bool {
        self.commands_allowed()
            && self.current().is_some_and(|tab| {
                (tab.state.ready() || tab.state.closed()) && !tab.saving && !tab.files.busy()
            })
    }

    pub(super) fn new_window(&mut self, move_tab: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.open_windows(move_tab, Default::default(), w, cx);
    }

    pub(super) fn open_windows(
        &mut self,
        move_tab: bool,
        mut queue: std::collections::VecDeque<rusterm_session::layout::SavedWindow>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.windows.opening() || self.shutting_down || move_tab && !self.movable() {
            return;
        }
        let attempt = self.current().filter(|_| move_tab).map(|t| t.session.id);
        let group = &self.windows.group;
        let number = group.last.get() + 1;
        group.last.set(number);
        group.opening.set(true);
        let windows = Windows {
            number,
            group: group.clone(),
        };
        let mut seed = Seed {
            windows: windows.clone(),
            runtime: self.runtime.clone(),
            manager: self.manager.clone(),
            store: self.store.for_window(number),
            profiles: self.profiles.snapshot(),
            language: self.language.for_window(),
            storage_error: self.storage_error.clone(),
            startup_present: self.startup.present,
        };
        let source = cx.weak_entity();
        let file_layout = self.file_layout.clone();
        let agent = self.selected_agent();
        let saved_window = queue.pop_front();
        let mut options = crate::window_options(cx);
        if let Some(saved) = &saved_window {
            let [x, y, width, height] = saved.bounds;
            let rect = Bounds::new(
                point(px(x), px(y)),
                size(px(width.max(580.)), px(height.max(430.))),
            );
            // A saved window can belong to a monitor that is no longer connected.
            if cx.displays().iter().any(|d| {
                let b = d.bounds();
                b.contains(&rect.origin)
                    && b.contains(&(rect.bottom_right() - point(px(1.), px(1.))))
            }) {
                options.window_bounds = Some(WindowBounds::Windowed(rect));
            }
        }
        let open = gpui_kit::open_window(options, cx, move |w, cx| {
            #[cfg(windows)]
            crate::configure_window(w);
            if let Some(view) = source.upgrade() {
                let latest = view.read(cx);
                seed.profiles = latest.profiles.snapshot();
                seed.startup_present = latest.startup.present;
                seed.language = latest.language.for_window();
            }
            cx.new(|cx| {
                let mut workspace = Self::build(seed, w, cx);
                workspace.file_layout = file_layout;
                if let Some(saved) = saved_window {
                    workspace.restore_layout(saved.layout, w, cx);
                    for (index, folders) in saved.folders {
                        if let Some(tab) = workspace.tabs.get_mut(index) {
                            tab.saved_folders = folders;
                        }
                    }
                    for preset in saved.tunnels {
                        if let Some(tab) = workspace.tabs.get_mut(preset.tab) {
                            tab.tunnels.restore(preset.rule);
                        }
                    }
                } else if let Some(provider) = agent {
                    workspace.scan_agent(provider, w, cx);
                }
                workspace
            })
        });
        cx.spawn_in(w, async move |view, cx| {
            let opened = open.await;
            windows.group.opening.set(false);
            let _ = view.update_in(cx, |this, w, cx| {
                if opened.is_err() {
                    this.window_notice = Some(tr::window_failed());
                } else if let Some(id) = attempt {
                    this.move_session(id, number, w, cx);
                } else if !queue.is_empty() {
                    this.open_windows(false, queue, w, cx);
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub(super) fn move_session(
        &mut self,
        attempt: SessionId,
        number: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.movable() || self.current().is_none_or(|t| t.session.id != attempt) {
            return;
        }
        let Some(index) = self.tabs.iter().position(|t| t.session.id == attempt) else {
            return;
        };
        let pinned = index < self.strip.pinned;
        let moved = self
            .windows
            .others()
            .into_iter()
            .find(|peer| peer.number == number)
            .and_then(|peer| {
                peer.update(cx, |other, target, cx| {
                    if !other.commands_allowed()
                        || other.commands.is_some()
                        || other.find.is_some()
                        || other.shutting_down
                    {
                        return false;
                    }
                    let mut tab = self.tabs.remove(index);
                    tab.id = other.next_id;
                    other.next_id += 1;
                    *tab.route.0.borrow_mut() = (cx.weak_entity(), tab.id);
                    tab.terminal = terminal::FrameCache::default();
                    tab.origin = point(px(0.), px(0.));
                    tab.files.rebind(target, cx);
                    let id = tab.id;
                    if pinned {
                        other.tabs.insert(other.strip.pinned, tab);
                        other.strip.pinned += 1;
                    } else {
                        other.tabs.push(tab);
                    }
                    other.switch(Some(id), target, cx);
                    target.activate_window();
                    true
                })
            });
        if moved == Some(true) {
            self.window_notice = None;
            self.after_remove(index, self.active.unwrap(), w, cx);
        } else {
            self.window_notice = Some(tr::window_busy());
            cx.notify();
        }
    }

    pub(super) fn close_window(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.shutting_down = true;
        self.equipment.stop();
        for tab in &self.tabs {
            tab.files.cancel();
            tab.session.disconnect();
        }
        let last = self.windows.alone();
        self.windows.retire(cx);
        if last {
            let shutdown = self.manager.shutdown();
            let wait = self.runtime.spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(8), shutdown).await;
            });
            cx.spawn_in(w, async move |_, cx| {
                let _ = wait.await;
                let _ = cx.update(|window, _| window.remove_window());
            })
            .detach();
            cx.notify();
        } else {
            w.remove_window();
        }
    }
}

#[cfg(test)]
mod tests;
