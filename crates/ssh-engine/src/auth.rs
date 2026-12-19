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
    WithPassword {
        password: String,
    },

    /// Called only after host verification. Never run a blocking vault read on Tokio.
    SavedPassword(Box<dyn FnOnce() -> Option<String> + Send + Sync>),

    /// Only offer the selected agent key after the server key has been verified.
    Agent {
        agent: crate::Agent,
        fingerprint: String,
    },

    Certificate {
        path: PathBuf,
        certificate: PathBuf,
        passphrase: Option<String>,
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

fn user_certificate(
    path: &std::path::Path,
    key: &russh::keys::PrivateKey,
) -> Option<russh::keys::Certificate> {
    use russh::keys::{Certificate, ssh_key::certificate::CertType};
    use std::{
        io::Read,
        time::{SystemTime, UNIX_EPOCH},
    };
    let mut text = String::new();
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    file.take(262145).read_to_string(&mut text).ok()?;
    if text.len() > 262144 {
        return None;
    }
    let cert = Certificate::from_openssh(text.trim()).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    if cert.cert_type() != CertType::User
        || cert.public_key() != key.public_key().key_data()
        || !(cert.valid_after()..cert.valid_before()).contains(&now)
    {
        return None;
    }
    cert.verify_signature().ok()?;
    Some(cert)
}

async fn file_login(
    handle: &mut Handle<SshHandler>,
    username: &str,
    path: PathBuf,
    passphrase: Option<String>,
    certificate: Option<PathBuf>,
) -> Result<russh::client::AuthResult, SshError> {
    let passphrase = passphrase.map(Zeroizing::new);
    let (key, certificate) = tokio::task::spawn_blocking(move || {
        let key = load_secret_key(path, passphrase.as_deref().map(String::as_str))
            .map_err(SshError::PrivateKeyLoadFailed)?;
        let certificate = certificate
            .map(|file| user_certificate(&file, &key).ok_or(SshError::CertificateInvalid))
            .transpose()?;
        Ok::<_, SshError>((key, certificate))
    })
    .await
    .map_err(|_| SshError::KeyReaderStopped)??;
    let hash = handle
        .best_supported_rsa_hash()
        .await
        .map_err(SshError::AuthenticationFailed)?
        .flatten();
    let alg = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
    match certificate {
        Some(cert) => handle.authenticate_openssh_cert(username, alg, cert).await,
        None => handle.authenticate_publickey(username, alg).await,
    }
    .map_err(SshError::AuthenticationFailed)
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
                file_login(handle, username, path, passphrase, None).await?
            }
            Self::Certificate {
                path,
                certificate,
                passphrase,
            } => file_login(handle, username, path, passphrase, Some(certificate)).await?,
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
