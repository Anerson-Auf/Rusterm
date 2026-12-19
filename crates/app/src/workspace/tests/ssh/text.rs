use russh_sftp::{
    extensions::{POSIX_RENAME, PosixRenameExtension},
    protocol::{
        Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle, SftpString,
        Status, StatusCode, Version,
    },
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(crate) struct State {
    pub files: HashMap<String, (Vec<u8>, u32)>,
    pub race: Option<Vec<u8>>,
    pub read_bytes: usize,
    pub posix: bool,
    pub replaced: usize,
    pub ptys: usize,
    pub empty_password: Vec<bool>,
    pub shells: usize,
}

#[derive(Default, Clone)]
pub(crate) struct Disk(pub Arc<Mutex<State>>, bool);

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}
fn path(handle: &SftpHandle) -> &str {
    std::str::from_utf8(handle.as_bytes()).unwrap()
}

fn stat(data: &[u8], mode: u32) -> FileAttributes {
    FileAttributes {
        size: Some(data.len() as u64),
        mtime: Some(42),
        atime: Some(42),
        permissions: Some(mode),
        uid: Some(20),
        gid: Some(30),
        ..Default::default()
    }
}

impl Disk {
    pub(crate) fn new(posix: bool) -> Self {
        let disk = Self::default();
        {
            let mut s = disk.0.lock().unwrap();
            s.posix = posix;
            s.files
                .insert("/app.txt".into(), (b"first\r\n".to_vec(), 0o100640));
            s.files.insert("/link".into(), (vec![], 0o120777));
        }
        disk
    }
    fn attrs(&self, id: u32, name: &str) -> Result<Attrs, StatusCode> {
        let s = self.0.lock().unwrap();
        let attrs = if name == "/" {
            stat(&[], 0o40755)
        } else {
            let (bytes, mode) = s.files.get(name).ok_or(StatusCode::NoSuchFile)?;
            stat(bytes, *mode)
        };
        Ok(Attrs { id, attrs })
    }
}

impl russh_sftp::server::Handler for Disk {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, StatusCode> {
        let mut v = Version::new();
        if self.0.lock().unwrap().posix {
            v.extensions.insert(POSIX_RENAME.into(), "1".into());
        }
        Ok(v)
    }
    async fn realpath(&mut self, id: u32, name: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::dummy(if name == "." { "/".into() } else { name })],
        })
    }
    async fn opendir(&mut self, id: u32, name: SftpString) -> Result<Handle, StatusCode> {
        self.1 = false;
        Ok(Handle {
            id,
            handle: name.to_str().unwrap().into(),
        })
    }
    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, StatusCode> {
        if self.1 {
            return Err(StatusCode::Eof);
        }
        self.1 = true;
        let s = self.0.lock().unwrap();
        Ok(Name {
            id,
            files: s
                .files
                .iter()
                .map(|(name, (data, mode))| File::new(&name[1..], stat(data, *mode)))
                .collect(),
        })
    }
    async fn lstat(&mut self, id: u32, name: SftpString) -> Result<Attrs, StatusCode> {
        self.attrs(id, name.to_str().unwrap())
    }
    async fn fstat(&mut self, id: u32, h: SftpHandle) -> Result<Attrs, StatusCode> {
        self.attrs(id, path(&h))
    }
    async fn open(
        &mut self,
        id: u32,
        name: SftpString,
        flags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let mut s = self.0.lock().unwrap();
        let name = name.to_str().unwrap();
        if flags.contains(OpenFlags::WRITE) {
            assert!(flags.contains(OpenFlags::CREATE | OpenFlags::EXCLUDE));
            assert!(name.starts_with("/.rusterm-") && name.ends_with(".part"));
            assert_eq!(attrs.permissions, Some(0o600));
            assert!(s.files.insert(name.into(), (vec![], 0o100600)).is_none());
        } else if !s.files.contains_key(name) {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle {
            id,
            handle: name.into(),
        })
    }
    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }
    async fn read(
        &mut self,
        id: u32,
        h: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let mut s = self.0.lock().unwrap();
        let bytes = &s.files[path(&h)].0;
        let at = offset as usize;
        if at >= bytes.len() {
            return Err(StatusCode::Eof);
        }
        let data = bytes[at..bytes.len().min(at + len as usize)].to_vec();
        s.read_bytes += data.len();
        Ok(Data { id, data })
    }
    async fn write(
        &mut self,
        id: u32,
        h: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let mut s = self.0.lock().unwrap();
        if let Some(replacement) = s.race.take() {
            s.files.get_mut("/app.txt").unwrap().0 = replacement;
        }
        let bytes = &mut s.files.get_mut(path(&h)).unwrap().0;
        assert_eq!(offset as usize, bytes.len());
        bytes.extend(data);
        Ok(ok(id))
    }
    async fn fsetstat(
        &mut self,
        id: u32,
        h: SftpHandle,
        attr: FileAttributes,
    ) -> Result<Status, StatusCode> {
        let mut s = self.0.lock().unwrap();
        let mode = &mut s.files.get_mut(path(&h)).unwrap().1;
        *mode = (*mode & 0o170000) | attr.permissions.unwrap();
        Ok(ok(id))
    }
    async fn remove(&mut self, id: u32, name: SftpString) -> Result<Status, StatusCode> {
        let name = name.to_str().unwrap();
        assert!(name.starts_with("/.rusterm-"));
        self.0.lock().unwrap().files.remove(name);
        Ok(ok(id))
    }
    async fn rename(
        &mut self,
        id: u32,
        from: SftpString,
        to: SftpString,
    ) -> Result<Status, StatusCode> {
        let mut s = self.0.lock().unwrap();
        if s.files.contains_key(to.to_str().unwrap()) {
            return Err(StatusCode::Failure);
        }
        let item = s.files.remove(from.to_str().unwrap()).unwrap();
        s.files.insert(to.to_str().unwrap().into(), item);
        Ok(ok(id))
    }
    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, StatusCode> {
        assert_eq!(request, POSIX_RENAME);
        let rename: PosixRenameExtension = russh_sftp::de::from_bytes(&mut data.into()).unwrap();
        let mut s = self.0.lock().unwrap();
        assert!(s.posix);
        let item = s.files.remove(rename.oldpath.to_str().unwrap()).unwrap();
        s.files
            .insert(rename.newpath.to_str().unwrap().into(), item);
        s.replaced += 1;
        Ok(Packet::Status(ok(id)))
    }
}
