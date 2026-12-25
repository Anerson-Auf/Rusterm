use rusterm_i18n as tr;
use rusterm_ssh_engine::TransportFailure;
use std::io::ErrorKind;

#[derive(Debug)]
pub(super) enum Source {
    Gateway,
    Read,
    Write,
    Ssh,
    FileWorker,
    Resume,
}

#[derive(Debug)]
pub(crate) struct Loss {
    source: Source,
    cause: Option<TransportFailure>,
}

impl Loss {
    pub(super) fn new(source: Source, cause: Option<TransportFailure>) -> Self {
        Self { source, cause }
    }

    pub(crate) fn message(&self) -> &'static str {
        use TransportFailure::*;
        match (&self.source, self.cause) {
            (Source::Gateway, _) => tr::lost_gateway(),
            (Source::FileWorker, _) => tr::lost_worker(),
            (_, Some(PeerDisconnect(_))) => tr::lost_peer(),
            (_, Some(KeepaliveTimeout)) => tr::lost_keepalive(),
            (_, Some(Timeout | Socket(ErrorKind::TimedOut, _))) => tr::lost_timeout(),
            (_, Some(Socket(ErrorKind::ConnectionReset, _))) => tr::lost_reset(),
            (_, Some(Socket(ErrorKind::ConnectionAborted, _))) => tr::lost_aborted(),
            (_, Some(Eof | Socket(ErrorKind::UnexpectedEof, _))) => tr::lost_eof(),
            (_, Some(Socket(..))) => tr::lost_socket(),
            (_, Some(Protocol)) => tr::lost_protocol(),
            (Source::Resume, None) => tr::lost_resume(),
            (Source::Read, None) => tr::lost_read(),
            (Source::Write, None) => tr::lost_write(),
            (Source::Ssh, None) => tr::lost_socket(),
        }
    }
}
