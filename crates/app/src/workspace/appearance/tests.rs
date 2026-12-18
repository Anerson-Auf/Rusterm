use super::{PRESETS, Profiles, Target, Workspace, apply, colors, default_palette, terminal};
use gpui_kit::{AppContext, TestAppContext, base::Root, px, size, test::TestWindowExt};

#[test]
fn graphite_surfaces_are_neutral() {
    let palette = default_palette();
    for rgb in [palette.background, palette.panel, palette.terminal] {
        assert_eq!(rgb, (rgb & 0xff) * 0x010101);
    }
    assert!(palette.terminal < palette.background && palette.background < palette.panel);
}

#[gpui_kit::test]
fn preview_cancel_and_apply_to_open_terminals(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        apply(default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for (width, height) in [(580., 430.), (1140., 744.)] {
        let mut view = None;
        let handle = cx.open_window(size(px(width), px(height)), |w, cx| {
            let workspace = cx.new(|cx| {
                Workspace::with_profiles(
                    runtime.handle().clone(),
                    Ok(Profiles::default()),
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
            w.click("colors", cx);
            w.render_frame(cx);
            for (i, (_, preset)) in PRESETS.iter().enumerate() {
                let button = w.find(("preset", i));
                assert!(button.visible() && button.bounds().right() <= px(width));
                w.click(("preset", i), cx);
                w.render_frame(cx);
                let editor = view.read(cx).editor.as_ref().unwrap();
                assert_eq!(editor.value(cx).unwrap(), *preset);
                assert_eq!(colors(cx).palette, default_palette());
            }
            w.press("escape", cx);
            w.render_frame(cx);
            assert!(view.read(cx).editor.is_none());
            assert!(w.find("host").visible());
            assert_eq!(colors(cx).palette, default_palette());
            if width < 900. {
                return;
            }

            view.update(cx, |this, cx| {
                this.start(Target::Local, w, cx);
                this.start(Target::Local, w, cx);
            });
            w.render_frame(cx);
            w.click("colors", cx);
            w.render_frame(cx);
            w.click(("preset", 4usize), cx);
            let input = view.read(cx).editor.as_ref().unwrap().fields[3].clone();
            input.update(cx, |field, cx| field.set_value("#bad", w, cx));
            w.render_frame(cx);
            assert!(view.read(cx).editor.as_ref().unwrap().value(cx).is_err());
            w.click("save-colors", cx);
            w.render_frame(cx);
            assert!(view.read(cx).editor.as_ref().unwrap().error.is_some());
            assert_eq!(colors(cx).palette, default_palette());

            w.click(("preset", 4usize), cx);
            w.render_frame(cx);
            assert!(view.read(cx).editor.as_ref().unwrap().error.is_none());
            w.click(("color", 3usize), cx);
            w.press("ctrl-a", cx);
            w.input("#AF327B", cx);
            w.render_frame(cx);
            let mut custom = PRESETS[4].1;
            custom.accent = 0xaf327b;
            view.update(cx, |this, cx| {
                let editor = this.editor.as_ref().unwrap();
                assert_eq!(editor.value(cx).unwrap(), custom);
                assert!(editor.error.is_none());
                this.apply_colors(custom, w, cx);
                this.start(Target::Local, w, cx);
            });
            w.render_frame(cx);
            assert_eq!(colors(cx).palette, custom);
            let workspace = view.read(cx);
            assert!(workspace.editor.is_none());
            assert_eq!(workspace.tabs.len(), 3);
            for tab in &workspace.tabs {
                assert_eq!(tab.screen.colors(), terminal(custom));
            }
        })
        .unwrap();
    }
}
