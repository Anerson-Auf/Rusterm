use crate::Profile;
use ring::digest::{Context as Digest, SHA256};
use std::{io, sync::Arc};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(windows)]
mod windows;

/// An opaque address in Windows Credential Manager.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CredentialId(pub(crate) Address);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Address {
    Server(i64, Uuid),
    Account([u8; 32]),
}

impl CredentialId {
    #[cfg(test)]
    pub(crate) fn new(server: i64) -> Self {
        Self(Address::Server(server, Uuid::new_v4()))
    }

    pub(crate) fn account(profile: &Profile, pin: &str) -> Option<Self> {
        if profile.key.is_some() || profile.validate().is_err() || pin.is_empty() {
            return None;
        }
        // Keep the length-prefixed target names used by manual logins.
        let mut digest = Digest::new(&SHA256);
        for value in [profile.endpoint().as_str(), profile.user.as_str(), pin] {
            digest.update(&(value.len() as u64).to_le_bytes());
            digest.update(value.as_bytes());
        }
        Some(Self(Address::Account(
            digest.finish().as_ref().try_into().ok()?,
        )))
    }
}

pub type CredentialData = Zeroizing<Vec<u8>>;

/// Blocking operations. Missing entries are a successful deletion.
pub trait CredentialStore: Send + Sync {
    fn get(&self, id: CredentialId) -> io::Result<Option<CredentialData>>;
    fn save(&self, id: CredentialId, data: &[u8]) -> io::Result<()>;
    fn remove(&self, id: CredentialId) -> io::Result<()>;
}

pub(crate) fn system() -> Option<Arc<dyn CredentialStore>> {
    #[cfg(windows)]
    {
        Some(Arc::new(windows::Windows))
    }
    #[cfg(not(windows))]
    {
        None
    }
}
