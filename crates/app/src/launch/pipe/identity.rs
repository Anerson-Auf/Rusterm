use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use windows_sys::Win32::{
    Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_STATISTICS, TokenStatistics},
    System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
};

#[derive(PartialEq, Eq)]
pub(super) struct Identity {
    image: Vec<u16>,
    pub logon: u64,
}

impl Identity {
    pub fn read(pid: u32) -> io::Result<Self> {
        // Keep the process handle open while querying both its executable and logon token.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut image = vec![0u16; 32768];
        let mut len = image.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(process.as_raw_handle(), 0, image.as_mut_ptr(), &mut len)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        image.truncate(len as usize);
        let mut raw = std::ptr::null_mut();
        if unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut raw) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut info = TOKEN_STATISTICS::default();
        let size = std::mem::size_of_val(&info) as u32;
        // TokenStatistics returns a fixed-size structure with no borrowed data.
        if unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenStatistics,
                std::ptr::from_mut(&mut info).cast(),
                size,
                &mut len,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let id = info.AuthenticationId;
        Ok(Self {
            image,
            logon: ((id.HighPart as u64) << 32) | u64::from(id.LowPart),
        })
    }

    pub fn check(&self, pid: u32) -> io::Result<()> {
        if pid == 0 || Self::read(pid)? != *self {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}
