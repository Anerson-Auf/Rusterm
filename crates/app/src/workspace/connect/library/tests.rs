use super::{Profile, Profiles, SavedServer, Workspace, appearance};
use gpui_kit::{AppContext, px, size};
use gpui_kit::{TestAppContext, base::Root, test::TestWindowExt};

#[gpui_kit::test]
fn find_server_by_group_and_load_without_a_secret(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(1140.), px(744.)), |w, cx| {
        let mut profiles = Profiles::default();
        for i in 0..50 {
            profiles.servers.push(SavedServer {
                id: i.to_string(),
                name: format!("{}-{i}", "node".repeat(18)),
                group: format!("Стойка {i}"),
                favorite: i == 42,
                profile: Profile {
                    host: format!("node-{i}.example"),
                    user: "ops".into(),
                    port: 2222,
                    key: None,
                },
            });
        }
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(profiles),
                Default::default(),
                w,
                cx,
            )
        });
        view = Some(workspace.clone());
        Root::new(workspace, w, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("not-saved", cx);
        w.click("filter-servers", cx);
        w.input("стойка 42", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let bounds = w.find(("saved-host", 42usize)).bounds();
        assert!(
            bounds.right() <= px(1140.) && bounds.size.width <= px(300.),
            "{bounds:?}"
        );
        w.click(("saved-host", 42usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("node-42.example"));
        let form = &view.read(cx).form;
        assert!(form.secret.read(cx).value().is_empty());
        assert_eq!(form.library.id.as_deref(), Some("42"));
        assert!(form.library.favorite);
        w.press("ctrl-k", cx);
        w.input("Стойка 38", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("node-38.example"));
        assert_eq!(w.find("server-group").value(), Some("Стойка 38"));
    })
    .unwrap();
}
