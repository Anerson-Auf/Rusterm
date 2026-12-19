use super::super::{Profiles, Workspace, appearance};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, base::Root, px, size};
use russh::{
    Channel, ChannelId, Disconnect, Pty,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use std::{sync::Arc, time::Duration};

struct Echo(Option<Channel<Msg>>);
impl server::Handler for Echo {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, _: &str) -> Result<server::Auth, Self::Error> {
        match user {
            "two-step" | "reject" => Ok(server::Auth::Reject {
                proceed_with_methods: Some((&[russh::MethodKind::KeyboardInteractive][..]).into()),
                partial_success: user == "two-step",
            }),
            _ => Ok(server::Auth::Accept),
        }
    }

    async fn auth_keyboard_interactive(
        &mut self,
        _: &str,
        _: &str,
        response: Option<server::Response<'_>>,
    ) -> Result<server::Auth, Self::Error> {
        let Some(mut response) = response else {
            return Ok(server::Auth::Partial {
                name: "Test gateway".into(),
                instructions: "Read this notice".into(),
                prompts: vec![].into(),
            });
        };
        let Some(first) = response.next() else {
            return Ok(server::Auth::Partial {
                name: "Login".into(),
                instructions: "Enter both fields".into(),
                prompts: vec![("Account".into(), true), ("Code".into(), false)].into(),
            });
        };
        if first.as_ref() == b"test-account"
            && response.next().as_deref() == Some(&b"test-code"[..])
            && response.next().is_none()
        {
            Ok(server::Auth::Accept)
        } else {
            Ok(server::Auth::reject())
        }
    }
    async fn channel_open_direct_tcpip(
        &mut self,
        _: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if host == "127.0.0.1" && port == 1234 {
            reply.accept().await;
        }
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0 = Some(channel);
        reply.accept().await;
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0 = None;
        session.channel_success(id)
    }
    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if data == b"disconnect" {
            return session.disconnect(Disconnect::ByApplication, "test", "en");
        }
        session.data(id, data.to_vec())
    }
}

pub(crate) async fn echo() -> (u16, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        auth_rejection_time: Duration::from_millis(1),
        auth_rejection_time_initial: Some(Duration::from_millis(1)),
        ..Default::default()
    });
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        drop(listener);
        if let Ok(session) = server::run_stream(config, socket, Echo(None)).await {
            let _ = session.await;
        }
    });
    (port, fingerprint)
}

pub(crate) fn first(
    cx: &mut TestAppContext,
    profiles: Profiles,
    rt: &tokio::runtime::Runtime,
) -> (Entity<Workspace>, AnyWindowHandle) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    let mut entity = None;
    let handle = cx.open_window(size(px(1140.), px(744.)), |w, cx| {
        let view = cx.new(|cx| {
            Workspace::with_profiles(rt.handle().clone(), Ok(profiles), Default::default(), w, cx)
        });
        entity = Some(view.clone());
        Root::new(view, w, cx)
    });
    (entity.unwrap(), handle.into())
}

#[track_caller]
pub(crate) fn wait(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    view: &Entity<Workspace>,
    ready: impl Fn(&Workspace) -> bool,
) {
    for _ in 0..400 {
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(5)).await });
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        if cx.update(|cx| ready(view.read(cx))) {
            return;
        }
    }
    let state = cx.update(|cx| view.read(cx).current().map(|t| (t.state.label(), t.saving)));
    panic!("session did not reach expected state, got {state:?}");
}
