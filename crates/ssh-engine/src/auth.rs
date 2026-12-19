use std::{path::PathBuf, sync::Arc};

use russh::{
    client::Handle,
    keys::{PrivateKeyWithHashAlg, load_secret_key},
};
use zeroize::Zeroizing;

use crate::{errors::SshError, handler::SshHandler};

pub enum AuthMethod {
    KeyboardInteractive,

    /// With password.
    WithPassword { password: String },

    /// Called only after host verification. Never run a blocking vault read on Tokio.
    SavedPassword(Box<dyn FnOnce() -> Option<String> + Send + Sync>),

    /// Only offer the selected agent key after the server key has been verified.
    Agent {
        agent: crate::Agent,
        fingerprint: String,
    },

    /// With private key.
    PrivateKey {
        path: PathBuf,
        passphrase: Option<String>,
    },
}

impl<F: FnOnce() -> AuthMethod> From<F> for AuthMethod {
    fn from(load: F) -> Self {
        load()
    }
}

pub(crate) enum Next {
    Accepted,
    Prompt,
}

impl AuthMethod {
    pub(crate) async fn authenticate(
        self,
        handle: &mut Handle<SshHandler>,
        username: &str,
    ) -> Result<Next, SshError> {
        let res = match self {
            Self::KeyboardInteractive => return Ok(Next::Prompt),
            Self::WithPassword { password } => handle
                .authenticate_password(username, password)
                .await
                .map_err(SshError::AuthenticationFailed)?,

            Self::SavedPassword(read) => {
                let mut password = tokio::task::spawn_blocking(move || read().map(Zeroizing::new))
                    .await
                    .ok()
                    .flatten()
                    .ok_or(SshError::PasswordUnavailable)?;
                handle
                    .authenticate_password(username, std::mem::take(&mut *password))
                    .await
                    .map_err(SshError::AuthenticationFailed)?
            }

            Self::Agent { agent, fingerprint } => {
                agent.authenticate(handle, username, &fingerprint).await?
            }

            Self::PrivateKey { path, passphrase } => {
                let passphrase = passphrase.map(Zeroizing::new);
                let key = Arc::new(
                    tokio::task::spawn_blocking(move || {
                        load_secret_key(path, passphrase.as_deref().map(String::as_str))
                    })
                    .await
                    .map_err(|_| SshError::KeyReaderStopped)?
                    .map_err(SshError::PrivateKeyLoadFailed)?,
                );

                let hash = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(SshError::AuthenticationFailed)?
                    .flatten();

                let alg = PrivateKeyWithHashAlg::new(key, hash);

                handle
                    .authenticate_publickey(username, alg)
                    .await
                    .map_err(SshError::AuthenticationFailed)?
            }
        };

        match res {
            russh::client::AuthResult::Success => Ok(Next::Accepted),
            russh::client::AuthResult::Failure {
                partial_success: true,
                remaining_methods,
            } if remaining_methods.contains(&russh::MethodKind::KeyboardInteractive) => {
                Ok(Next::Prompt)
            }
            _ => Err(SshError::AuthenticationRejected),
        }
    }
}
