use super::*;
use russh_sftp::protocol::{Attrs, File, Handle, Name, SftpHandle, Status};
use std::sync::{Arc, Mutex};
use tokio::io::duplex;

#[derive(Clone, Default)]
struct Host(Arc<Mutex<Vec<String>>>);

impl Host {
    fn record(&self, id: u32, op: &str, path: SftpString) -> Status {
        self.0
            .lock()
            .unwrap()
            .push(format!("{op} {}", path.to_str().unwrap()));
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        }
    }
}

impl russh_sftp::server::Handler for Host {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
        let name = if path == "/redirect" {
            "/else".into()
        } else {
            path
        };
        Ok(Name {
            id,
            files: vec![File::dummy(name)],
        })
    }
    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let mut attrs = FileAttributes::empty();
        match path.to_str().unwrap() {
            "/" | "/to" | "/docs" | "/docs/dir" | "/docs/dir/sub" => attrs.set_dir(true),
            "/docs/log" | "/docs/existing" => {
                attrs.set_regular(true);
                attrs.size = Some(7);
            }
            "/docs/link" | "/redirect" => attrs.set_symlink(true),
            "/docs/denied" => return Err(StatusCode::PermissionDenied),
            _ => return Err(StatusCode::NoSuchFile),
        }
        attrs.atime = Some(42);
        attrs.mtime = Some(42);
        Ok(Attrs { id, attrs })
    }
    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        assert_eq!(
            flags.bits(),
            (OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE).bits()
        );
        self.record(id, "create", path);
        Ok(Handle {
            id,
            handle: "new".into(),
        })
    }
    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(self.record(id, "close", "new".into()))
    }
    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _: FileAttributes,
    ) -> Result<Status, StatusCode> {
        Ok(self.record(id, "mkdir", path))
    }
    async fn rename(
        &mut self,
        id: u32,
        from: SftpString,
        to: SftpString,
    ) -> Result<Status, StatusCode> {
        Ok(self.record(id, &format!("rename {}", from.to_str().unwrap()), to))
    }
    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        Ok(self.record(id, "remove", path))
    }
    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        Ok(self.record(id, "rmdir", path))
    }
}

fn item(name: &str) -> Entry {
    Entry {
        name: name.into(),
        stamp: Some(std::time::UNIX_EPOCH + Duration::from_secs(42)),
        hidden: false,
        size: 7,
        directory: name == "dir",
    }
}

async fn server() -> Result<(Files, Host)> {
    let host = Host::default();
    let (client, server) = duplex(8192);
    russh_sftp::server::run(server, host.clone()).await;
    Ok((Files(SftpSession::new(client).await?), host))
}

#[tokio::test]
async fn sends_exclusive_create_rename_and_nonrecursive_remove() -> Result<()> {
    let (client, host) = server().await?;
    let token = CancellationToken::new();
    for change in [
        Change::NewFile("новый".into()),
        Change::NewFolder("releases".into()),
        Change::Rename(item("log"), "old".into()),
        Change::Move(item("dir"), "/to/".into()),
        Change::Delete(item("log")),
        Change::Delete(item("dir")),
    ] {
        client.change("/docs", &change, &token).await?;
    }
    assert_eq!(
        *host.0.lock().unwrap(),
        [
            "create /docs/новый",
            "close new",
            "mkdir /docs/releases",
            "rename /docs/log /docs/old",
            "rename /docs/dir /to/dir",
            "remove /docs/log",
            "rmdir /docs/dir"
        ]
    );
    Ok(())
}

#[tokio::test]
async fn stale_names_links_failed_checks_and_cancellation_send_no_writes() -> Result<()> {
    let (client, host) = server().await?;
    let token = CancellationToken::new();
    for change in [
        Change::NewFile("existing".into()),
        Change::NewFolder("..".into()),
        Change::NewFile("denied".into()),
        Change::NewFolder("link".into()),
        Change::Rename(item("log"), "existing".into()),
        Change::Rename(item("log"), "sub/log".into()),
        Change::Move(item("dir"), "/docs/dir/sub".into()),
        Change::Move(item("dir"), "/redirect".into()),
        Change::Move(item("log"), "/to/../docs".into()),
        Change::Delete(item("link")),
        Change::Delete(item("../log")),
        Change::Delete(Entry {
            directory: true,
            ..item("log")
        }),
        Change::Delete(Entry {
            size: 8,
            ..item("log")
        }),
        Change::Delete(Entry {
            stamp: Some(std::time::UNIX_EPOCH),
            ..item("log")
        }),
    ] {
        assert!(
            client.change("/docs", &change, &token).await.is_err(),
            "{change:?}"
        );
    }
    token.cancel();
    assert!(
        client
            .change("/docs", &Change::Delete(item("log")), &token)
            .await
            .is_err()
    );
    assert!(host.0.lock().unwrap().is_empty());
    Ok(())
}
