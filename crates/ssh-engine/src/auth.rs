use std::{path::PathBuf, sync::Arc};

use russh::{
    client::Handle,
    keys::{PrivateKeyWithHashAlg, load_secret_key},
};

use crate::{errors::SshError, handler::SshHandler};

pub enum AuthMethod {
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

impl AuthMethod {
    pub(crate) async fn authenticate(
        self,
        handle: &mut Handle<SshHandler>,
        username: &str,
    ) -> Result<(), SshError> {
        let res = match self {
            Self::WithPassword { password } => handle
                .authenticate_password(username, password)
                .await
                .map_err(SshError::AuthenticationFailed)?,

            Self::SavedPassword(read) => {
                let password = tokio::task::spawn_blocking(read)
                    .await
                    .ok()
                    .flatten()
                    .ok_or(SshError::PasswordUnavailable)?;
                handle
                    .authenticate_password(username, password)
                    .await
                    .map_err(SshError::AuthenticationFailed)?
            }

            Self::Agent { agent, fingerprint } => {
                agent.authenticate(handle, username, &fingerprint).await?
            }

            Self::PrivateKey { path, passphrase } => {
                let key = Arc::new(
                    tokio::task::spawn_blocking(move || {
                        load_secret_key(path, passphrase.as_deref())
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

        if !res.success() {
            return Err(SshError::AuthenticationRejected);
        }

        Ok(())
    }
}
