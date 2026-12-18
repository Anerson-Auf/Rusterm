use std::borrow::Cow;

// A transition release is signed by the previous key. Its embedded key
// applies to subsequent updates in both the app and its copied helper.
pub(super) fn select<'a>(policy: &str, installed: &'a [u8]) -> Option<Cow<'a, [u8]>> {
    let policy = policy.trim();
    if policy == "installed" {
        return (!installed.is_empty() && installed.len() <= 4096)
            .then_some(Cow::Borrowed(installed));
    }
    if policy.is_empty()
        || policy.len() > 8192
        || !policy.len().is_multiple_of(2)
        || !policy.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    (0..policy.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&policy[i..i + 2], 16).ok())
        .collect::<Option<Vec<_>>>()
        .map(Cow::Owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_explicit_installed_policy_uses_the_disk_key() {
        let local = b"installed public key";
        assert_eq!(&*select("installed\n", local).unwrap(), local);
        assert!(select("installed", &[]).is_none());
        assert!(select("installed", &vec![0; 4097]).is_none());
        for invalid in [
            "",
            "aa0",
            "ab xf",
            "zz",
            "+1",
            "аб",
            "installed-key",
            "00 1",
            &"01".repeat(4097),
        ] {
            assert!(select(invalid, local).is_none());
        }
        assert_eq!(&*select("Af08\r\n", local).unwrap(), [0xaf, 8]);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "generates two disposable update signing keys with PowerShell 7"]
    fn signed_transition_retires_the_previous_signer() {
        use crate::updates::verify_with;
        use semver::Version;
        use std::os::windows::process::CommandExt;
        use std::{fs, path::Path, process::Command};
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        let temp = tempfile::tempdir().unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packaging/windows/tests/key-rotation.ps1");
        let status = Command::new("pwsh")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(script)
            .arg("-Fixture")
            .arg(temp.path())
            .status()
            .unwrap();
        assert!(status.success());
        let read = |name: &str| fs::read(temp.path().join(name)).unwrap();
        let installed = read("previous/update-key.der");
        let next = read("next/update-key.der");
        let policy = String::from_utf8(read("next/update-key.hex")).unwrap();
        let previous_sig = read("previous/app.sig");
        let next_sig = read("next/app.sig");
        let version = Version::new(9, 1, 3);
        let data = b"Rusterm test payload";
        let before = select("installed", &installed).unwrap();
        assert!(verify_with(&version, &before, data, &previous_sig).is_ok());
        assert!(verify_with(&version, &before, data, &next_sig).is_err());
        for local in [&installed, &next] {
            let after = select(&policy, local).unwrap();
            assert_eq!(after.as_ref(), next);
            assert!(verify_with(&version, &after, data, &next_sig).is_ok());
            assert!(verify_with(&version, &after, data, &previous_sig).is_err());
            assert!(verify_with(&version, &after, b"changed", &next_sig).is_err());
            assert!(verify_with(&Version::new(9, 1, 4), &after, data, &next_sig).is_err());
        }
    }
}
