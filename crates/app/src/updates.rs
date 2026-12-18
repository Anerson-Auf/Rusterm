mod key;
#[cfg(windows)]
pub(crate) mod windows;

pub type ApplyUpdate = Box<dyn FnOnce() -> Result<(), String> + Send>;
#[derive(Clone, Copy, Default)]
pub enum UpdateProgress {
    #[default]
    Connecting,
    Downloading {
        bytes: u64,
        total: Option<u64>,
        bytes_per_second: u64,
    },
    Verifying,
}
use ring::{digest, signature};
use rusterm_i18n as tr;
use semver::Version;
use serde_json::Value;
use std::{
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

const LATEST: &str = "https://api.github.com/repos/Anerson-Auf/Rusterm/releases/latest";
const DOWNLOAD: &str = "https://github.com/Anerson-Auf/Rusterm/releases/download";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LIMIT: usize = 256 * 1024 * 1024;
const SIGNING_POLICY: &str = include_str!("updates/update-key.hex");

pub fn directory() -> Result<PathBuf, String> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|p| p.to_owned()))
        .filter(|p| {
            cfg!(all(windows, target_arch = "x86_64")) && p.join("update-key.der").is_file()
        })
        .ok_or_else(|| tr::install_for_updates().into())
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn state() -> Result<PathBuf, String> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(tr::local_app_data())?)
            .join("Rusterm")
            .join("Updates"),
    )
}
pub async fn postpone(version: String) -> Result<(), String> {
    let dir = state()?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::write(dir.join("later"), format!("{version} {}", now() + 86400))
        .await
        .map_err(|e| e.to_string())
}
fn asset(v: &Version) -> String {
    format!("Rusterm-{v}-windows-x64-update.bin")
}
fn newer(tag: &str) -> Result<Option<Version>, String> {
    let v = Version::parse(tag.strip_prefix('v').ok_or_else(tr::release_metadata)?)
        .map_err(|_| tr::release_metadata())?;
    Ok((v.pre.is_empty()
        && v.build.is_empty()
        && v > Version::parse(CURRENT).expect("package version"))
    .then_some(v))
}
async fn download(
    url: &str,
    max: usize,
    progress: Option<&watch::Sender<UpdateProgress>>,
) -> Result<Vec<u8>, String> {
    let mut res = reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!("Rusterm/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(if max == LIMIT { 300 } else { 15 }))
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .send()
        .await
        .map_err(|_| tr::github_error())?;
    if res.status() == 404 && url == LATEST {
        return Ok(Vec::new());
    }
    if !res.status().is_success() {
        return Err(tr::github_status(res.status()));
    }
    let total = res.content_length();
    if total.is_some_and(|size| size > max as u64) {
        return Err(tr::asset_size().into());
    }
    let started = Instant::now();
    let mut last_report = None;
    let mut data = Vec::with_capacity(total.unwrap_or_default() as usize);
    while let Some(bytes) = res.chunk().await.map_err(|_| tr::download_interrupted())? {
        if data.len() + bytes.len() > max {
            return Err(tr::asset_size().into());
        }
        data.extend_from_slice(&bytes);
        if let Some(tx) = progress {
            let elapsed = started.elapsed();
            if last_report.is_none_or(|last| elapsed - last >= Duration::from_millis(120))
                || total == Some(data.len() as u64)
            {
                last_report = Some(elapsed);
                tx.send(UpdateProgress::Downloading {
                    bytes: data.len() as u64,
                    total,
                    bytes_per_second: (data.len() as f64 / elapsed.as_secs_f64().max(0.1)) as u64,
                })
                .map_err(|_| tr::update_cancelled())?;
            }
        }
    }
    if total.is_some_and(|n| n != data.len() as u64) {
        return Err(tr::incomplete_download().into());
    }
    Ok(data)
}
pub async fn check(manual: bool) -> Result<Option<String>, String> {
    directory()?;
    let bytes = download(LATEST, 2 * 1024 * 1024, None).await?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let metadata: Value = serde_json::from_slice(&bytes).map_err(|_| tr::release_metadata())?;
    if metadata["draft"] != false || metadata["prerelease"] != false {
        return Ok(None);
    }
    let Some(v) = newer(
        metadata["tag_name"]
            .as_str()
            .ok_or_else(tr::release_metadata)?,
    )?
    else {
        return Ok(None);
    };
    let assets = metadata["assets"]
        .as_array()
        .ok_or_else(tr::release_metadata)?;
    let name = asset(&v);
    for expected in [name.clone(), format!("{name}.sig")] {
        if !assets
            .iter()
            .any(|a| a["name"].as_str() == Some(expected.as_str()) && a["state"] == "uploaded")
        {
            return Err(tr::no_signed_update().into());
        }
    }
    if !manual
        && let Ok(value) = tokio::fs::read_to_string(state()?.join("later")).await
        && let Some((tag, time)) = value.split_once(' ')
        && tag == v.to_string()
        && time.parse::<u64>().unwrap_or_default() > now()
    {
        return Ok(None);
    }
    Ok(Some(v.to_string()))
}
fn verify(policy: &str, v: &Version, key: &[u8], data: &[u8], sig: &[u8]) -> Result<(), String> {
    let key = key::select(policy, key).ok_or_else(tr::signature_error)?;
    verify_with(v, &key, data, sig)
}

fn verify_with(v: &Version, key: &[u8], data: &[u8], sig: &[u8]) -> Result<(), String> {
    let hash = digest::digest(&digest::SHA256, data);
    let hex: String = hash
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let payload = format!("Rusterm/windows-x64/app/{v}/{hex}");
    signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA256, key)
        .verify(payload.as_bytes(), sig)
        .map_err(|_| tr::signature_error().into())
}
pub async fn prepare(
    version: String,
    progress: watch::Sender<UpdateProgress>,
) -> Result<ApplyUpdate, String> {
    let dir = directory()?;
    use tokio::io::AsyncReadExt;
    let mut key = Vec::new();
    tokio::fs::File::open(dir.join("update-key.der"))
        .await
        .map_err(|e| e.to_string())?
        .take(4097)
        .read_to_end(&mut key)
        .await
        .map_err(|e| e.to_string())?;
    if key.len() > 4096 {
        return Err(tr::signature_error().into());
    }
    let v = newer(&format!("v{version}"))?.ok_or_else(tr::release_metadata)?;
    let url = format!("{DOWNLOAD}/v{v}/{}", asset(&v));
    let sig = download(&format!("{url}.sig"), 1024, None).await?;
    let data = download(&url, LIMIT, Some(&progress)).await?;
    progress
        .send(UpdateProgress::Verifying)
        .map_err(|_| tr::update_cancelled())?;
    tokio::task::spawn_blocking(move || {
        verify(SIGNING_POLICY, &v, &key, &data, &sig)?;
        #[cfg(windows)]
        return windows::stage(dir, v, &data, &sig).map_err(|e| tr::prepare_update(e));
        #[cfg(not(windows))]
        Err::<ApplyUpdate, String>(tr::windows_required().into())
    })
    .await
    .map_err(|_| tr::verification_interrupted())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_stable_newer_tags() {
        assert_eq!(newer(&format!("v{CURRENT}")).unwrap(), None);
        assert!(newer("v999.0.0-beta.1").unwrap().is_none());
        assert!(newer("v999.0.0/other").is_err());
        assert!(newer("v999.0.0").unwrap().is_some());
    }
    #[test]
    fn refuses_unsigned_executable() {
        assert!(
            verify(
                SIGNING_POLICY,
                &Version::new(1, 2, 3),
                b"bad key",
                b"exe",
                &[]
            )
            .is_err()
        );
    }
}
