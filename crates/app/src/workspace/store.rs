use super::*;
use rusterm_session::{ProfileWriter, SessionId};

enum Request {
    SaveServer(rusterm_session::SavedServer),
    RemoveServer(String),
    Session {
        id: SessionId,
        profile: Profile,
        fingerprint: Option<String>,
    },
}

pub(super) struct Store(tokio::sync::mpsc::Sender<Request>);

enum Destination {
    Session(SessionId, bool),
    Server(String, bool),
}
type Update = (Destination, anyhow::Result<Profiles>);

impl Store {
    fn start(
        runtime: &Handle,
        writer: Option<ProfileWriter>,
    ) -> (Self, tokio::sync::mpsc::Receiver<Update>) {
        let (send, mut jobs) = tokio::sync::mpsc::channel::<Request>(64);
        let (updates, recv) = tokio::sync::mpsc::channel(64);
        if let Some(mut writer) = writer {
            runtime.spawn_blocking(move || {
                while let Some(request) = jobs.blocking_recv() {
                    let update = match request {
                        Request::Session {
                            id,
                            profile,
                            fingerprint,
                        } => (
                            Destination::Session(id, fingerprint.is_some()),
                            match fingerprint {
                                Some(pin) => writer.trust(&profile, &pin),
                                None => writer.remember(&profile),
                            },
                        ),
                        Request::SaveServer(server) => (
                            Destination::Server(server.id.clone(), false),
                            writer.save_server(&server),
                        ),
                        Request::RemoveServer(id) => (
                            Destination::Server(id.clone(), true),
                            writer.remove_server(&id),
                        ),
                    };
                    if updates.blocking_send(update).is_err() {
                        break;
                    }
                }
            });
        }
        (Self(send), recv)
    }

    pub fn new(
        runtime: &Handle,
        writer: Option<ProfileWriter>,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let (store, mut recv) = Self::start(runtime, writer);
        cx.spawn(async move |view, cx| {
            while let Some((destination, result)) = recv.recv().await {
                if view
                    .update(cx, |this, cx| {
                        let error = match result {
                            Ok(snapshot) => {
                                this.profiles = snapshot;
                                None
                            }
                            Err(e) => Some(tr::save_profile(e)),
                        };
                        match destination {
                            Destination::Server(id, deleted) => {
                                this.server_written(id, deleted, error)
                            }
                            Destination::Session(id, trust) => {
                                if let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == id)
                                {
                                    tab.saving = false;
                                    if let Some(error) = error {
                                        tab.error = Some(error);
                                    } else if trust && let Some((_, answer)) = tab.trust.take() {
                                        tab.error = None;
                                        let _ = answer.send(());
                                    }
                                }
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

    pub fn save_server(&self, server: rusterm_session::SavedServer) -> bool {
        self.0.try_send(Request::SaveServer(server)).is_ok()
    }
    pub fn remove_server(&self, id: String) -> bool {
        self.0.try_send(Request::RemoveServer(id)).is_ok()
    }
    pub fn save(&self, tab: &mut Tab, fingerprint: Option<String>) {
        let Some(profile) = tab.profile.clone() else {
            return;
        };
        if tab.saving {
            return;
        }
        if self
            .0
            .try_send(Request::Session {
                id: tab.session.id,
                profile,
                fingerprint,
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
    use super::*;

    #[tokio::test]
    async fn queue_publishes_only_committed_snapshots_in_request_order() {
        let dir = tempfile::tempdir().unwrap();
        let initial = Profiles::open(dir.path()).unwrap();
        let (store, mut updates) = Store::start(&Handle::current(), initial.writer);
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
                })
                .await
                .unwrap();
        }
        drop(store);
        let (Destination::Session(id, trust), first) = updates.recv().await.unwrap() else {
            panic!()
        };
        assert_eq!(id, SessionId(0));
        assert!(trust);
        assert!(first.unwrap().recent.is_empty());
        let (Destination::Session(id, trust), denied) = updates.recv().await.unwrap() else {
            panic!()
        };
        assert_eq!(id, SessionId(1));
        assert!(trust && denied.is_err());
        let (Destination::Session(id, trust), saved) = updates.recv().await.unwrap() else {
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
