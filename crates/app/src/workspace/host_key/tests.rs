use super::{Profile, Profiles, SessionState, Target, tr};
use crate::workspace::tests::ssh::{first, hop, wait};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn replacing_a_changed_key_requires_an_exact_match_then_a_new_login(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, new) = rt.block_on(hop(None, 2));
    let dir = tempfile::tempdir().unwrap();
    use rusterm_session::credentials::{CredentialData, CredentialId, CredentialStore};
    use std::{io, sync::Arc};
    struct Vault;
    impl CredentialStore for Vault {
        fn get(&self, _: CredentialId) -> io::Result<Option<CredentialData>> {
            panic!("key replacement must block password lookup")
        }
        fn save(&self, _: CredentialId, _: &[u8]) -> io::Result<()> {
            panic!("unexpected password save")
        }
        fn remove(&self, _: CredentialId) -> io::Result<()> {
            panic!("unexpected password deletion")
        }
    }
    let open = || Profiles::open_with_store(dir.path(), Some(Arc::new(Vault))).unwrap();
    let profile = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "ops".into(),
        key: None,
    };
    let old = format!("SHA256:{}", "A".repeat(43));
    let mut writer = open().writer.unwrap();
    writer.trust(&profile, &old).unwrap();
    writer.remember_login(&profile, &old, None).unwrap();
    drop(writer);
    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.new_window(false, w, cx))
    })
    .unwrap();
    cx.run_until_parked();
    let peer = cx.update(|cx| view.read(cx).windows.others().pop().unwrap());
    let other = peer.view.upgrade().unwrap();
    cx.update_window(peer.window, |_, w, cx| {
        other.update(cx, |v, cx| v.load_profile(&profile, w, cx))
    })
    .unwrap();
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: profile.clone(),
            secret: String::new(),
            pin: Some(old.clone()),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.closed())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("review-host-key", cx);
        w.render_frame(cx);
        w.press("escape", cx);
        assert!(view.read(cx).host_review.is_none());
        w.render_frame(cx);
        w.click("review-host-key", cx);
        w.render_frame(cx);
        w.input(&old, cx);
        w.click("replace-host-key", cx);
        w.render_frame(cx);
        assert_eq!(
            view.read(cx).host_review.as_ref().unwrap().error.as_deref(),
            Some(tr::host_mismatch())
        );
        w.click("review-fingerprint", cx);
        w.press("ctrl-a", cx);
        w.input(&new, cx);
        w.press("enter", cx);
        assert_eq!(open().equipment_pin(&profile).as_ref(), Some(&old));
        assert!(!view.read(cx).host_review.as_ref().unwrap().busy);
        w.click("replace-host-key", cx);
        assert!(view.read(cx).host_review.as_ref().unwrap().busy);
        w.press("escape", cx);
        assert!(view.read(cx).host_review.is_some());
        assert!(other.read(cx).store.replacing_key(Some(&profile)));
        let mut alternate = profile.clone();
        alternate.port = 1;
        assert!(!other.read(cx).store.replacing_key(Some(&alternate)));
        peer.window
            .update(cx, |_, w, cx| {
                w.render_frame(cx);
                #[cfg(windows)]
                {
                    w.click("use-account-password", cx);
                    assert!(other.read(cx).tabs.is_empty());
                }
                w.click("connect", cx);
                assert!(other.read(cx).tabs.is_empty());
            })
            .unwrap();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.host_review.is_none());
    assert_eq!(open().fingerprint(&profile).as_ref(), Some(&new));
    assert!(open().equipment_pin(&profile).is_none());
    cx.update_window(handle, |_, w, cx| {
        let v = view.read(cx);
        assert_eq!(v.manager.active(), 0);
        assert!(!other.read(cx).store.replacing_key(None));
        assert_eq!(
            other.read(cx).profiles.fingerprint(&profile).as_ref(),
            Some(&new)
        );
        assert!(matches!(
            v.current().unwrap().state,
            SessionState::Disconnected(_)
        ));
        assert_eq!(v.profiles.fingerprint(&profile).as_ref(), Some(&new));
        w.render_frame(cx);
        w.click("retry", cx);
        w.render_frame(cx);
        w.click("connect", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready() && !t.saving)
    });
    assert_eq!(open().equipment_pin(&profile).as_ref(), Some(&new));
    cx.update(|cx| view.read(cx).current().unwrap().session.disconnect());
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}
