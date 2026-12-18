use super::*;
use rusterm_session::SessionId;

struct Request {
    id: SessionId,
    profile: Profile,
    fingerprint: Option<String>,
}

pub(super) struct Store(tokio::sync::mpsc::Sender<Request>);

impl Store {
    pub fn new(runtime: &Handle, mut profiles: Profiles, cx: &mut Context<Workspace>) -> Self {
        let (send, mut jobs) = tokio::sync::mpsc::channel::<Request>(64);
        let (updates, mut recv) = tokio::sync::mpsc::channel(64);
        runtime.spawn(async move {
            while let Some(Request {
                id,
                profile,
                fingerprint,
            }) = jobs.recv().await
            {
                let trust = fingerprint.is_some();
                let mut next = profiles.clone();
                let result = tokio::task::spawn_blocking(move || {
                    match fingerprint {
                        Some(pin) => next.trust(&profile, pin)?,
                        None => next.remember(profile)?,
                    }
                    Ok::<_, anyhow::Error>(next)
                })
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r);
                if let Ok(ref snapshot) = result {
                    profiles = snapshot.clone();
                }
                if updates.send((id, trust, result)).await.is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |view, cx| {
            while let Some((id, trust, result)) = recv.recv().await {
                if view
                    .update(cx, |this, cx| {
                        let error = match result {
                            Ok(snapshot) => {
                                this.profiles = snapshot;
                                None
                            }
                            Err(e) => Some(format!("Не удалось сохранить профиль. {e}")),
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
        Self(send)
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
            .try_send(Request {
                id: tab.session.id,
                profile,
                fingerprint,
            })
            .is_ok()
        {
            tab.saving = true;
        } else {
            tab.error = Some("Очередь сохранения недоступна. Повтори попытку.".into());
        }
    }
}
