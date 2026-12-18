use super::*;
use russh_sftp::protocol::{File, Handle, Name, SftpString, Status};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::io::duplex;

#[derive(Clone, Copy)]
enum End {
    Eof,
    Empty,
    Denied,
    Cancel,
}

struct Host {
    end: End,
    sent: bool,
    closed: Arc<AtomicBool>,
}

impl russh_sftp::server::Handler for Host {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, _: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::dummy("/logs")],
        })
    }

    async fn opendir(&mut self, id: u32, _: SftpString) -> Result<Handle, StatusCode> {
        Ok(Handle {
            id,
            handle: "directory".into(),
        })
    }

    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, StatusCode> {
        if self.sent {
            return match self.end {
                End::Denied => Err(StatusCode::PermissionDenied),
                End::Empty => Ok(Name {
                    id,
                    files: Vec::new(),
                }),
                End::Eof => Err(StatusCode::Eof),
                End::Cancel => panic!("read past cancellation"),
            };
        }
        self.sent = true;
        let mut link = File::dummy("link");
        link.attrs.permissions = Some(0o120777);
        Ok(Name {
            id,
            files: vec![
                File::dummy("."),
                File::dummy(".."),
                File::dummy("../bad"),
                File::dummy(vec![0xff]),
                link,
                File::dummy("видео"),
                File::dummy("data"),
            ],
        })
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        self.closed.store(true, Ordering::Release);
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        })
    }
}

#[tokio::test]
async fn close_directory_on_eof_invalid_packet_error_and_cancellation() -> Result<()> {
    for end in [End::Eof, End::Empty, End::Denied, End::Cancel] {
        let closed = Arc::new(AtomicBool::new(false));
        let (client, server) = duplex(8192);
        russh_sftp::server::run(
            server,
            Host {
                end,
                sent: false,
                closed: closed.clone(),
            },
        )
        .await;
        let reader = DirectoryReader(RawSftpSession::new(client));
        reader.0.init().await?;
        let token = CancellationToken::new();
        let mut pages = 0;
        let result = reader
            .list(".", &token, |path, page| {
                assert_eq!(path, "/logs");
                assert_eq!(page.len(), 2);
                assert_eq!(page[0].name, "видео");
                pages += 1;
                if matches!(end, End::Cancel) {
                    token.cancel();
                }
            })
            .await;
        assert_eq!(pages, 1);
        assert!(closed.load(Ordering::Acquire));
        if matches!(end, End::Eof) {
            let listing = result?;
            assert_eq!(listing.skipped, 3);
            assert_eq!(listing.entries[0].name, "data");
            assert_eq!(listing.entries[1].name, "видео");
        } else {
            assert!(result.is_err());
        }
    }
    Ok(())
}
