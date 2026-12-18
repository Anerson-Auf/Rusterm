use crate::{SshError, handler::SshHandler};
use russh::{
    client::{AuthResult, Handle},
    keys::{
        Error, HashAlg, PublicKey,
        agent::{
            AgentIdentity,
            client::{AgentClient, AgentStream},
        },
    },
};

type Client = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

/// Select a local agent. Each authentication owns a separate connection.
pub enum Agent {
    OpenSsh,
    #[cfg(windows)]
    Pageant,
    /// An agent transport already opened by the caller.
    Connected(Box<dyn AgentStream + Send + Unpin>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentKey {
    pub algorithm: String,
    pub fingerprint: String,
}

impl Agent {
    async fn connect(self) -> Result<Client, SshError> {
        match self {
            #[cfg(windows)]
            Self::OpenSsh => AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
                .await
                .map(AgentClient::dynamic),
            #[cfg(unix)]
            Self::OpenSsh => AgentClient::connect_env().await.map(AgentClient::dynamic),
            #[cfg(not(any(windows, unix)))]
            Self::OpenSsh => return Err(SshError::AgentUnavailable),
            #[cfg(windows)]
            Self::Pageant => AgentClient::connect_pageant()
                .await
                .map(AgentClient::dynamic),
            Self::Connected(stream) => Ok(AgentClient::connect(stream)),
        }
        .map_err(|_| SshError::AgentUnavailable)
    }

    /// List public keys for explicit selection. Comments may contain personal data.
    pub async fn keys(self) -> Result<Vec<AgentKey>, SshError> {
        let mut client = self.connect().await?;
        Ok(public_keys(&mut client)
            .await?
            .map(|key| AgentKey {
                algorithm: key.algorithm().to_string(),
                fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            })
            .collect())
    }

    pub(crate) async fn authenticate(
        self,
        handle: &mut Handle<SshHandler>,
        username: &str,
        fingerprint: &str,
    ) -> Result<AuthResult, SshError> {
        let mut client = self.connect().await?;
        if let Some(binding) = handle.agent_session_binding() {
            // Older agents reject the optional extension. A transport failure
            // leaves the stream unusable and must stop authentication.
            match client.bind_session(binding, false).await {
                Ok(()) | Err(Error::AgentFailure) => {}
                Err(_) => return Err(SshError::AgentUnavailable),
            }
        }
        let key = public_keys(&mut client)
            .await?
            .find(|key| key.fingerprint(HashAlg::Sha256).to_string() == fingerprint)
            .ok_or(SshError::AgentKeyMissing)?;
        let hash = if key.algorithm().is_rsa() {
            handle
                .best_supported_rsa_hash()
                .await
                .map_err(SshError::AuthenticationFailed)?
                .flatten()
        } else {
            None
        };
        handle
            .authenticate_publickey_with(username, key, hash, &mut client)
            .await
            .map_err(|_| SshError::AgentSigningFailed)
    }
}

async fn public_keys(
    client: &mut Client,
) -> Result<impl Iterator<Item = PublicKey> + use<>, SshError> {
    let identities = client
        .request_identities()
        .await
        .map_err(|_| SshError::AgentUnavailable)?;
    // A certificate can share its key fingerprint with a different login identity.
    Ok(identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        }))
}
