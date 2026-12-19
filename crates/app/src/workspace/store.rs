use super::*;
use rusterm_session::{ProfileWriter, ServerChange, SessionId};

enum Request {
    Session {
        id: SessionId,
        profile: Profile,
        fingerprint: Option<String>,
        password: Option<rusterm_session::PasswordSave>,
    },
    Library(ServerChange),
    Startup(Option<rusterm_session::layout::Layout>),
}

pub(super) struct Store(tokio::sync::mpsc::Sender<Request>);

enum Update {
    Session(SessionId, bool, anyhow::Result<Profiles>),
    Library(anyhow::Result<(Profiles, Option<i64>)>),
    Startup(anyhow::Result<bool>),
}

impl Store {
    fn start(
        executor: &BackgroundExecutor,
        writer: Option<ProfileWriter>,
    ) -> (Self, tokio::sync::mpsc::Receiver<Update>) {
        let (send, mut jobs) = tokio::sync::mpsc::channel::<Request>(64);
        let (updates, recv) = tokio::sync::mpsc::channel(64);
        if let Some(mut writer) = writer {
            executor
                .spawn(async move {
                    while let Some(request) = jobs.recv().await {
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
                            Request::Library(change) => Update::Library(writer.edit(change)),
                            Request::Startup(layout) => Update::Startup(
                                writer
                                    .save_startup(layout.as_ref())
                                    .map(|()| layout.is_some()),
                            ),
                        };
                        if updates.send(update).await.is_err() {
                            break;
                        }
                    }
                })
                .detach();
        }
        (Self(send), recv)
    }

    pub fn new(writer: Option<ProfileWriter>, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let (store, mut recv) = Self::start(cx.background_executor(), writer);
        cx.spawn_in(w, async move |view, cx| {
            while let Some(update) = recv.recv().await {
                if view
                    .update_in(cx, |this, w, cx| {
                        let (id, trust, result) = match update {
                            Update::Session(id, trust, result) => (id, trust, result),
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
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        store
    }

    pub fn startup(&self, layout: Option<rusterm_session::layout::Layout>) -> bool {
        self.0.try_send(Request::Startup(layout)).is_ok()
    }

    pub fn edit(&self, change: ServerChange) -> bool {
        self.0.try_send(Request::Library(change)).is_ok()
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
        if self
            .0
            .try_send(Request::Session {
                id: tab.session.id,
                profile,
                fingerprint,
                password,
            })
            .is_ok()
        {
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
                .send(Request::Session {
                    id: SessionId(index as u64),
                    profile: profile.clone(),
                    fingerprint: fingerprint.map(String::from),
                    password: None,
                })
                .await
                .unwrap();
        }
        drop(store);
        let Update::Session(id, trust, first) = updates.recv().await.unwrap() else {
            panic!()
        };
        assert_eq!(id, SessionId(0));
        assert!(trust);
        assert!(first.unwrap().recent.is_empty());
        let Update::Session(id, trust, denied) = updates.recv().await.unwrap() else {
            panic!()
        };
        assert_eq!(id, SessionId(1));
        assert!(trust && denied.is_err());
        let Update::Session(id, trust, saved) = updates.recv().await.unwrap() else {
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
