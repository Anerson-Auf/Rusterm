use super::*;
use rusterm_session::bookmarks;
use rusterm_session::{ProfileWriter, ServerChange, SessionId, snippets as library};

use rusterm_session::{bundle, settings::Settings};
use std::sync::Arc;
type Install = (Settings, Arc<bundle::Plan>, Vec<bool>);

enum Request {
    Session {
        id: SessionId,
        profile: Profile,
        fingerprint: Option<String>,
        verified: Option<String>,
        password: Option<rusterm_session::PasswordSave>,
    },
    Settings(
        Box<rusterm_session::settings::Settings>,
        tokio::sync::oneshot::Sender<anyhow::Result<()>>,
    ),
    ReplaceHost(Profile, rusterm_session::HostKeyChange, String),
    Library(ServerChange),
    Tunnel(SessionId, ServerChange),
    Bookmarks(
        bookmarks::Owner,
        bookmarks::Change,
        tokio::sync::oneshot::Sender<anyhow::Result<Vec<String>>>,
    ),
    Bundle(
        Box<Settings>,
        tokio::sync::oneshot::Sender<anyhow::Result<bundle::Bundle>>,
    ),
    Install(Box<Install>),
    Snippets(library::Change),
    Startup(Option<rusterm_session::layout::Layout>),
}

pub(super) struct Store {
    jobs: tokio::sync::mpsc::Sender<(usize, Request)>,
    pub(super) confirm_upgrade: Option<tokio::sync::oneshot::Sender<()>>,
    pub(super) history: Option<rusterm_session::equipment::history::History>,
    window: usize,
    replacing: std::rc::Rc<std::cell::RefCell<Option<String>>>,
}

enum Update {
    Installed(Box<(Settings, anyhow::Result<bundle::Applied>)>),
    UpgradeFailed(String),
    Session(SessionId, bool, anyhow::Result<Profiles>),
    ReplaceHost(anyhow::Result<Profiles>),
    Library(anyhow::Result<(Profiles, Option<i64>)>),
    Tunnel(SessionId, anyhow::Result<Profiles>),
    Startup(anyhow::Result<bool>),
    Snippets(anyhow::Result<library::Snapshot>),
}

impl Update {
    fn apply(self, this: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
        let (id, trust, result) = match self {
            Update::Installed(_) => return,
            Update::UpgradeFailed(message) => {
                this.storage_error = Some(message.clone());
                this.update = updater::Update::Message(tr::read_profiles(message));
                cx.notify();
                return;
            }
            Update::Session(id, trust, result) => (id, trust, result),
            Update::ReplaceHost(result) => {
                this.finish_host_change(result, w, cx);
                return;
            }
            Update::Snippets(result) => {
                this.finish_snippets(result, w, cx);
                return;
            }
            Update::Startup(result) => {
                this.finish_layout(result, cx);
                return;
            }
            Update::Tunnel(id, result) => {
                this.finish_tunnel_edit(id, result, cx);
                return;
            }
            Update::Library(result) => {
                this.finish_server_edit(result, w, cx);
                return;
            }
        };
        let error = match result {
            Ok(snapshot) => {
                this.show_profiles(snapshot, cx);
                None
            }
            Err(e) => Some(tr::save_profile(e)),
        };
        if let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == id) {
            tab.saving = false;
            if let Some(error) = error {
                tab.error = Some(error);
            } else if trust && let Some((_, answer)) = tab.trust.take() {
                tab.error = None;
                let _ = answer.send(());
            }
        }
        cx.notify();
    }
}

impl Store {
    fn start(
        executor: &BackgroundExecutor,
        writer: Option<ProfileWriter>,
    ) -> (Self, tokio::sync::mpsc::Receiver<(usize, Update)>) {
        let (send, mut jobs) = tokio::sync::mpsc::channel::<(usize, Request)>(64);
        let (updates, recv) = tokio::sync::mpsc::channel(64);
        let history = writer.as_ref().and_then(ProfileWriter::device_history);
        let mut confirm_upgrade = None;
        if let Some(mut writer) = writer {
            let confirmation = writer.upgrade_pending().then(|| {
                let (send, receive) = tokio::sync::oneshot::channel();
                confirm_upgrade = Some(send);
                receive
            });
            executor
                .spawn(async move {
                    if let Some(confirmation) = confirmation {
                        let result = match confirmation.await {
                            Ok(()) => writer.confirm_upgrade(),
                            Err(_) => Err(anyhow::anyhow!(tr::start_failed())),
                        };
                        if let Err(error) = result {
                            drop(writer);
                            let _ = updates
                                .send((1, Update::UpgradeFailed(error.to_string())))
                                .await;
                            return;
                        }
                    }
                    while let Some((origin, request)) = jobs.recv().await {
                        let update = match request {
                            Request::Session {
                                id,
                                profile,
                                fingerprint,
                                verified,
                                password,
                            } => {
                                let trust = fingerprint.is_some();
                                let result = match fingerprint {
                                    Some(pin) => writer.trust(&profile, &pin),
                                    None => verified
                                        .as_deref()
                                        .ok_or_else(|| anyhow::anyhow!(tr::host_changed()))
                                        .and_then(|pin| {
                                            writer.remember_login(&profile, pin, password)
                                        }),
                                };
                                Update::Session(id, trust, result)
                            }
                            Request::ReplaceHost(profile, change, verified) => Update::ReplaceHost(
                                writer.replace_host_key(&profile, &change, &verified),
                            ),
                            Request::Bundle(active, reply) => {
                                let _ = reply.send(writer.bundle(&active));
                                continue;
                            }
                            Request::Install(data) => {
                                let (settings, plan, choices) = *data;
                                let result = writer.apply_bundle(&settings, &plan, &choices);
                                Update::Installed(Box::new((settings, result)))
                            }
                            Request::Settings(settings, reply) => {
                                let _ = reply.send(writer.save_settings(&settings));
                                continue;
                            }
                            Request::Bookmarks(owner, change, reply) => {
                                let _ = reply.send(writer.bookmarks(owner, change));
                                continue;
                            }
                            Request::Snippets(change) => Update::Snippets(writer.snippets(change)),
                            Request::Library(change) => Update::Library(writer.edit(change)),
                            Request::Tunnel(id, change) => {
                                Update::Tunnel(id, writer.edit(change).map(|(p, _)| p))
                            }
                            Request::Startup(layout) => Update::Startup(
                                writer
                                    .save_startup(layout.as_ref())
                                    .map(|()| layout.is_some()),
                            ),
                        };
                        if updates.send((origin, update)).await.is_err() {
                            break;
                        }
                    }
                })
                .detach();
        }
        (
            Self {
                jobs: send,
                confirm_upgrade,
                history,
                window: 1,
                replacing: Default::default(),
            },
            recv,
        )
    }

    pub fn for_window(&self, number: usize) -> Self {
        Self {
            jobs: self.jobs.clone(),
            confirm_upgrade: None,
            history: self.history.clone(),
            window: number,
            replacing: self.replacing.clone(),
        }
    }

    pub fn new(
        writer: Option<ProfileWriter>,
        windows: windows::Windows,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let (store, mut recv) = Self::start(cx.background_executor(), writer);
        let replacing = store.replacing.clone();
        cx.spawn(async move |_, cx| {
            while let Some((origin, update)) = recv.recv().await {
                if let Update::Installed(outcome) = update {
                    let (before, result) = *outcome;
                    cx.update(|cx| settings::installed(&windows.all(), origin, before, result, cx));
                    continue;
                }
                if matches!(&update, Update::ReplaceHost(_)) {
                    replacing.borrow_mut().take();
                }
                let peers = windows.all();
                for peer in peers.iter().filter(|p| p.number != origin) {
                    let _ = peer.view.update(cx, |other, cx| {
                        match &update {
                            Update::UpgradeFailed(message) => {
                                other.storage_error = Some(message.clone());
                            }
                            Update::Session(_, _, Ok(profiles))
                            | Update::ReplaceHost(Ok(profiles))
                            | Update::Tunnel(_, Ok(profiles))
                            | Update::Library(Ok((profiles, _))) => {
                                other.show_profiles(profiles.snapshot(), cx)
                            }
                            Update::Snippets(Ok(entries)) => {
                                other.refresh_snippets(entries.clone(), cx)
                            }
                            Update::Startup(Ok(present)) => other.startup.present = *present,
                            _ => return,
                        }
                        cx.notify();
                    });
                }
                if let Some(peer) = peers.iter().find(|p| p.number == origin) {
                    cx.update(|app| {
                        peer.update(app, |this, w, cx| {
                            update.apply(this, w, cx);
                        });
                    });
                }
            }
        })
        .detach();
        store
    }

    fn enqueue(&self, request: Request) -> bool {
        self.jobs.try_send((self.window, request)).is_ok()
    }

    pub fn bundle(
        &self,
        active: Settings,
    ) -> tokio::sync::oneshot::Receiver<anyhow::Result<bundle::Bundle>> {
        let (send, recv) = tokio::sync::oneshot::channel();
        self.enqueue(Request::Bundle(Box::new(active), send));
        recv
    }

    pub fn install(&self, active: Settings, plan: Arc<bundle::Plan>, choices: Vec<bool>) -> bool {
        self.enqueue(Request::Install(Box::new((active, plan, choices))))
    }

    pub fn settings(
        &self,
        settings: rusterm_session::settings::Settings,
    ) -> tokio::sync::oneshot::Receiver<anyhow::Result<()>> {
        let (send, recv) = tokio::sync::oneshot::channel();
        self.enqueue(Request::Settings(Box::new(settings), send));
        recv
    }

    pub fn startup(&self, layout: Option<rusterm_session::layout::Layout>) -> bool {
        self.enqueue(Request::Startup(layout))
    }

    pub fn bookmarks(
        &self,
        owner: bookmarks::Owner,
        change: bookmarks::Change,
    ) -> tokio::sync::oneshot::Receiver<anyhow::Result<Vec<String>>> {
        let (send, recv) = tokio::sync::oneshot::channel();
        self.enqueue(Request::Bookmarks(owner, change, send));
        recv
    }

    pub fn snippets(&self, change: library::Change) -> bool {
        self.enqueue(Request::Snippets(change))
    }

    pub fn replacing_key(&self, profile: Option<&Profile>) -> bool {
        self.replacing
            .borrow()
            .as_ref()
            .is_some_and(|endpoint| profile.is_none_or(|p| &p.endpoint() == endpoint))
    }

    pub fn replace_host_key(
        &self,
        profile: Profile,
        change: rusterm_session::HostKeyChange,
        verified: String,
    ) -> bool {
        let endpoint = profile.endpoint();
        if self.replacing_key(None)
            || !self.enqueue(Request::ReplaceHost(profile, change, verified))
        {
            return false;
        }
        self.replacing.replace(Some(endpoint));
        true
    }

    pub fn tunnel(&self, id: SessionId, change: ServerChange) -> bool {
        self.enqueue(Request::Tunnel(id, change))
    }

    pub fn edit(&self, change: ServerChange) -> bool {
        self.enqueue(Request::Library(change))
    }

    pub fn save(&self, tab: &mut Tab, fingerprint: Option<String>) {
        let Some(profile) = tab.profile.clone() else {
            return;
        };
        if tab.saving {
            return;
        }
        let password = if let Some(key) = &fingerprint {
            if let Some(pending) = &mut tab.save_password {
                pending.trust(key);
            }
            None
        } else {
            tab.save_password.take()
        };
        if self.enqueue(Request::Session {
            id: tab.session.id,
            verified: tab.session.verified_fingerprint().map(str::to_owned),
            profile,
            fingerprint,
            password,
        }) {
            tab.saving = true;
        } else {
            tab.error = Some(tr::store_unavailable().into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Profile, Profiles, Request, SessionId, Store, Update};
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    async fn only_the_first_window_can_release_queued_writes_after_an_update(
        cx: &mut TestAppContext,
    ) {
        for accepted in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let candidate = Profiles::open_for_update(dir.path()).unwrap();
            let (mut store, mut updates) =
                cx.update(|cx| Store::start(cx.background_executor(), candidate.writer));
            assert!(store.for_window(2).confirm_upgrade.is_none());
            let confirm = store.confirm_upgrade.take().unwrap();
            let profile = Profile {
                host: "db.example".into(),
                user: "ops".into(),
                port: 22,
                key: None,
            };
            assert!(store.enqueue(Request::Session {
                id: SessionId(1),
                profile: profile.clone(),
                fingerprint: Some("pin".into()),
                verified: None,
                password: None,
            }));
            cx.run_until_parked();
            assert!(matches!(
                updates.try_recv(),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty)
            ));
            if accepted {
                confirm.send(()).unwrap();
                assert!(matches!(
                    updates.recv().await.unwrap().1,
                    Update::Session(_, true, Ok(_))
                ));
            } else {
                drop(confirm);
                assert!(matches!(
                    updates.recv().await.unwrap().1,
                    Update::UpgradeFailed(_)
                ));
            }
            drop(store);
            assert!(updates.recv().await.is_none());
            let reopened = Profiles::open_for_update(dir.path()).unwrap();
            assert_eq!(
                reopened.fingerprint(&profile).as_deref(),
                accepted.then_some("pin")
            );
            assert_eq!(reopened.writer.unwrap().upgrade_pending(), !accepted);
        }
    }

    #[gpui_kit::test]
    async fn queue_publishes_only_committed_snapshots_in_request_order(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let initial = Profiles::open(dir.path()).unwrap();
        let (store, mut updates) =
            cx.update(|cx| Store::start(cx.background_executor(), initial.writer));
        let profile = Profile {
            host: "db.example".into(),
            user: "ops".into(),
            port: 22,
            key: None,
        };
        for (index, fingerprint) in [Some("pin"), Some("replacement"), None]
            .into_iter()
            .enumerate()
        {
            store
                .jobs
                .send((
                    1,
                    Request::Session {
                        id: SessionId(index as u64),
                        profile: profile.clone(),
                        fingerprint: fingerprint.map(String::from),
                        verified: Some("pin".into()),
                        password: None,
                    },
                ))
                .await
                .unwrap();
        }
        drop(store);
        let Update::Session(id, trust, first) = updates.recv().await.unwrap().1 else {
            panic!()
        };
        assert_eq!(id, SessionId(0));
        assert!(trust);
        assert!(first.unwrap().recent.is_empty());
        let Update::Session(id, trust, denied) = updates.recv().await.unwrap().1 else {
            panic!()
        };
        assert_eq!(id, SessionId(1));
        assert!(trust && denied.is_err());
        let Update::Session(id, trust, saved) = updates.recv().await.unwrap().1 else {
            panic!()
        };
        assert_eq!(id, SessionId(2));
        assert!(!trust);
        let saved = saved.unwrap();
        assert!(saved.writer.is_none());
        assert_eq!(saved.fingerprint(&profile).as_deref(), Some("pin"));
        assert!(updates.recv().await.is_none());
        assert_eq!(Profiles::open(dir.path()).unwrap().recent, [profile]);
    }
}
