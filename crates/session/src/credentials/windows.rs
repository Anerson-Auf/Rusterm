use super::{Address, CredentialId, CredentialStore, Zeroizing, io};
use windows_sys::Win32::{
    Foundation::ERROR_NOT_FOUND,
    Security::Credentials::{
        CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
        CredDeleteW, CredFree, CredReadW, CredWriteW,
    },
};
use zeroize::Zeroize;

pub(super) struct Windows;

fn target(id: CredentialId) -> Vec<u16> {
    let suffix = match id.0 {
        Address::Server(server, key) => format!("{server}/{key}"),
        Address::Account(hash) => hash.iter().map(|b| format!("{b:02x}")).collect(),
    };
    format!("Rusterm/SSH/{suffix}")
        .encode_utf16()
        .chain([0])
        .collect()
}

fn missing(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NOT_FOUND as i32)
}

fn entry(name: &mut [u16], bytes: &mut [u8]) -> io::Result<CREDENTIALW> {
    if bytes.is_empty() || bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlob: bytes.as_mut_ptr(),
        CredentialBlobSize: bytes.len() as u32,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    })
}

struct Allocation(*mut CREDENTIALW);
impl Drop for Allocation {
    fn drop(&mut self) {
        // CredReadW returns a single allocation including the blob.
        unsafe { CredFree(self.0.cast()) }
    }
}

fn copy_blob(bytes: &mut [u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    if bytes.is_empty() || bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        bytes.zeroize();
        return Err(io::ErrorKind::InvalidData.into());
    }
    let copy = Zeroizing::new(bytes.to_vec());
    bytes.zeroize();
    Ok(copy)
}

impl CredentialStore for Windows {
    fn get(&self, id: CredentialId) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let name = target(id);
        let mut ptr = std::ptr::null_mut();
        // name is NUL terminated and ptr is a writable out parameter.
        if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) } == 0 {
            let error = io::Error::last_os_error();
            return if missing(&error) {
                Ok(None)
            } else {
                Err(error)
            };
        }
        if ptr.is_null() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let allocation = Allocation(ptr);
        // The returned CREDENTIALW owns a writable CredentialBlobSize-byte buffer until CredFree.
        let record = unsafe { &*allocation.0 };
        if record.CredentialBlob.is_null()
            || record.CredentialBlobSize > CRED_MAX_CREDENTIAL_BLOB_SIZE
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                record.CredentialBlob,
                record.CredentialBlobSize as usize,
            )
        };
        copy_blob(bytes).map(Some)
    }

    fn save(&self, id: CredentialId, data: &[u8]) -> io::Result<()> {
        let mut name = target(id);
        let mut bytes = Zeroizing::new(data.to_vec());
        let record = entry(&mut name, &mut bytes)?;
        // Both pointed-to buffers live until this synchronous call returns.
        if unsafe { CredWriteW(&record, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn remove(&self, id: CredentialId) -> io::Result<()> {
        let name = target(id);
        // name is a NUL-terminated UTF-16 target in the Rusterm namespace.
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let error = io::Error::last_os_error();
            if !missing(&error) {
                return Err(error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_passwords_keep_the_original_windows_target() {
        let profile = crate::Profile {
            host: "host".into(),
            user: "user".into(),
            port: 22,
            key: None,
        };
        let id = CredentialId::account(&profile, "key").unwrap();
        assert_eq!(
            String::from_utf16(&target(id)).unwrap(),
            "Rusterm/SSH/dade2dc177f01144e79e34033fda90b9bc346ebdfec87813d03bf818fee93e65\0"
        );
    }

    #[test]
    fn local_generic_records_have_scoped_names_and_bounded_wiped_blobs() {
        let id = CredentialId::new(73);
        let mut name = target(id);
        assert!(
            String::from_utf16(&name)
                .unwrap()
                .starts_with("Rusterm/SSH/73/")
        );
        assert_eq!(name.last(), Some(&0));
        assert_ne!(target(CredentialId::new(73)), name);
        let mut data = vec![47; CRED_MAX_CREDENTIAL_BLOB_SIZE as usize];
        let record = entry(&mut name, &mut data).unwrap();
        assert_eq!(record.Type, CRED_TYPE_GENERIC);
        assert_eq!(record.Persist, CRED_PERSIST_LOCAL_MACHINE);
        assert_eq!(record.CredentialBlobSize as usize, data.len());
        assert_eq!(record.CredentialBlob, data.as_mut_ptr());
        let copy = copy_blob(&mut data).unwrap();
        assert!(data.iter().all(|v| *v == 0));
        assert!(copy.iter().all(|v| *v == 47));
        data.push(9);
        assert!(entry(&mut name, &mut data).is_err());
        assert!(entry(&mut name, &mut []).is_err());
        assert!(missing(&io::Error::from_raw_os_error(
            ERROR_NOT_FOUND as i32
        )));
        assert!(!missing(&io::Error::from_raw_os_error(5)));
    }
}
