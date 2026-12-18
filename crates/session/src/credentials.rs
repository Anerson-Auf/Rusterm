use std::{io, sync::Arc};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(windows)]
mod windows;

/// An opaque reference scoped to one saved server.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CredentialId {
    pub(crate) server: i64,
    pub(crate) key: Uuid,
}

impl CredentialId {
    pub(crate) fn new(server: i64) -> Self {
        Self {
            server,
            key: Uuid::new_v4(),
        }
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
