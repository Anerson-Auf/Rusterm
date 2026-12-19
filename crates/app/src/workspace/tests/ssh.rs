use super::super::{Profiles, Workspace, appearance};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, base::Root, px, size};
use russh::{
    Channel, ChannelId, Disconnect, Pty,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use std::{sync::Arc, time::Duration};

pub(crate) mod text;

struct Echo {
    files: Option<text::Disk>,
    channel: Option<Channel<Msg>>,
    next: Option<u16>,
    shell: Option<ChannelId>,
}
impl server::Handler for Echo {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        if let Some(disk) = &self.files {
            disk.0
                .lock()
                .unwrap()
                .empty_password
                .push(password.is_empty());
        }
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
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(next) = self.next {
            if host == "inside.test" && port == u32::from(next) {
                let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", next)).await?;
                reply.accept().await;
                tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut channel.into_stream(), &mut stream)
                        .await;
                });
            }
        } else if host == "127.0.0.1" && port == 1234 {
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
        self.channel = Some(channel);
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
        if let Some(disk) = &self.files {
            disk.0.lock().unwrap().ptys += 1;
        }
        session.channel_success(id)
    }
    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if command == b"tmux list-sessions -F '#{session_name}'" {
            assert!(self.shell.is_some() && self.shell != Some(id));
            session.channel_success(id)?;
            let mut rows = String::from("build\nbuild\n-not-an-option\nbad;name\n");
            for i in 0..100 {
                rows.push_str(&format!("job-{i:02}\n"))
            }
            session.data(id, rows.into_bytes())?;
            session.exit_status_request(id, 0)?;
            session.eof(id)?;
            return session.close(id);
        }
        let with_processes = command.ends_with(b" && { echo processes; LC_ALL=C ps -eo pid=,pcpu=,rss=,comm= --sort=-pcpu 2>/dev/null | head -n 25; }");
        if command.strip_suffix(b" && { echo processes; LC_ALL=C ps -eo pid=,pcpu=,rss=,comm= --sort=-pcpu 2>/dev/null | head -n 25; }").unwrap_or(command)
            != b"head -n 1 /proc/stat && cat /proc/meminfo /proc/net/dev && LC_ALL=C df -Pk / && { printf 'uptime '; cat /proc/uptime; LC_ALL=C df -lPk 2>/dev/null | head -n 65; }"
        {
            return session.channel_failure(id);
        }
        assert!(self.shell.is_some() && self.shell != Some(id));
        session.channel_success(id)?;
        let sample = concat!(
            "cpu 1 2 3 4 5 6 7 8 9 10\nMemTotal: 1024 kB\nMemAvailable: 64 kB\n",
            "Inter-| Receive | Transmit\nprivate-interface: 123 0 0 0 0 0 0 0 456 0 0 0 0 0 0 0\n",
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n",
            "/dev/private 4096 2048 2048 50% /\nuptime 90061.12 11234.0\n",
            "/dev/data 8192 4096 4096 50% /data\n"
        );
        session.data(id, sample.as_bytes().to_vec())?;
        if with_processes {
            session.data(id,b"processes\n123 42.5 8192 worker\n".to_vec())?;
        }
        session.exit_status_request(id, 0)?;
        session.eof(id)?;
        session.close(id)
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(files) = self.files.clone()
            && name == "sftp"
        {
            session.channel_success(id)?;
            let stream = self.channel.take().unwrap().into_stream();
            russh_sftp::server::run(stream, files).await;
            return Ok(());
        }
        session.channel_failure(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = None;
        if let Some(disk) = &self.files {
            disk.0.lock().unwrap().shells += 1;
        }
        self.shell = Some(id);
        session.channel_success(id)
    }
    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if (self.files.is_some() || self.next.is_some()) && self.shell != Some(id) {
            return Ok(());
        }
        if data == b"disconnect" {
            return session.disconnect(Disconnect::ByApplication, "test", "en");
        }
        session.data(id, data.to_vec())
    }
}

pub(crate) async fn echo() -> (u16, String) {
    hop(None, 1).await
}

pub(crate) async fn hop(next: Option<u16>, attempts: usize) -> (u16, String) {
    serve(next, attempts, None).await
}

pub(crate) async fn serve(
    next: Option<u16>,
    attempts: usize,
    files: Option<text::Disk>,
) -> (u16, String) {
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
        for _ in 0..attempts {
            let (socket, _) = listener.accept().await.unwrap();
            let config = config.clone();
            let files = files.clone();
            tokio::spawn(async move {
                let peer = Echo {
                    files,
                    channel: None,
                    next,
                    shell: None,
                };
                if let Ok(session) = server::run_stream(config, socket, peer).await {
                    let _ = session.await;
                }
            });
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
