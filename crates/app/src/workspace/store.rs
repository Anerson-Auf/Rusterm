use super::*;
use rusterm_session::{ProfileWriter, ServerChange, SessionId, snippets as library};

enum Request {
    Session {
        id: SessionId,
        profile: Profile,
        fingerprint: Option<String>,
        password: Option<rusterm_session::PasswordSave>,
    },
    Settings(
        Box<rusterm_session::settings::Settings>,
        tokio::sync::oneshot::Sender<anyhow::Result<()>>,
    ),
    Library(ServerChange),
    Snippets(library::Change),
    Startup(Option<rusterm_session::layout::Layout>),
}

pub(super) struct Store(tokio::sync::mpsc::Sender<(usize, Request)>, usize);

enum Update {
    Session(SessionId, bool, anyhow::Result<Profiles>),
    Library(anyhow::Result<(Profiles, Option<i64>)>),
    Startup(anyhow::Result<bool>),
    Snippets(anyhow::Result<library::Snapshot>),
}

impl Update {
    fn apply(self, this: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
        let (id, trust, result) = match self {
            Update::Session(id, trust, result) => (id, trust, result),
            Update::Snippets(result) => {
                this.finish_snippets(result, w, cx);
                return;
            }
            Update::Startup(result) => {
                this.finish_layout(result, cx);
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
        if let Some(mut writer) = writer {
            executor
                .spawn(async move {
                    while let Some((origin, request)) = jobs.recv().await {
                        let update = match request {
                            Request::Session {
                                id,
                                profile,
                                fingerprint,
                                password,
                            } => {
                                let trust = fingerprint.is_some();
                                let result = match fingerprint {
                                    Some(pin) => writer.trust(&profile, &pin),
                                    None => writer.remember_login(&profile, password),
                                };
                                Update::Session(id, trust, result)
                            }
                            Request::Settings(settings, reply) => {
                                let _ = reply.send(writer.save_settings(&settings));
                                continue;
                            }
                            Request::Snippets(change) => Update::Snippets(writer.snippets(change)),
                            Request::Library(change) => Update::Library(writer.edit(change)),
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
        (Self(send, 1), recv)
    }

    pub fn for_window(&self, number: usize) -> Self {
        Self(self.0.clone(), number)
    }

    pub fn new(
        writer: Option<ProfileWriter>,
        windows: windows::Windows,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let (store, mut recv) = Self::start(cx.background_executor(), writer);
        cx.spawn(async move |_, cx| {
            while let Some((origin, update)) = recv.recv().await {
                let peers = windows.all();
                for peer in peers.iter().filter(|p| p.number != origin) {
                    let _ = peer.view.update(cx, |other, cx| {
                        match &update {
                            Update::Session(_, _, Ok(profiles))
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
        self.0.try_send((self.1, request)).is_ok()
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

    pub fn snippets(&self, change: library::Change) -> bool {
        self.enqueue(Request::Snippets(change))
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
                .0
                .send((
                    1,
                    Request::Session {
                        id: SessionId(index as u64),
                        profile: profile.clone(),
                        fingerprint: fingerprint.map(String::from),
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
