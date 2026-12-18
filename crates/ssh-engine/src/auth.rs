use std::{path::PathBuf, sync::Arc};

use russh::{
    client::Handle,
    keys::{PrivateKeyWithHashAlg, load_secret_key},
};

use crate::{errors::SshError, handler::SshHandler};

/// Choose password or key method.
pub enum AuthMethod {
    /// With password.
    WithPassword { password: String },

    /// With private key.
    PrivateKey {
        path: PathBuf,
        passphrase: Option<String>,
    },
}

impl AuthMethod {
    pub(crate) async fn authenticate(
        &self,
        handle: &mut Handle<SshHandler>,
        username: &str,
    ) -> Result<(), SshError> {
        let res = match self {
            Self::WithPassword { password } => handle
                .authenticate_password(username, password)
                .await
                .map_err(SshError::AuthenticationFailed)?,

            Self::PrivateKey { path, passphrase } => {
                let path = path.clone();
                let passphrase = passphrase.clone();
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
