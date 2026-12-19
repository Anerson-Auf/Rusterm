use super::{Equipment, Filter, Pass, Status, Workspace, equipment::Device, export::Export};
use gpui_kit::{AppContext, TestAppContext, base::Root, px, size, test::TestWindowExt};
use rusterm_session::Profiles;

#[gpui_kit::test]
fn last_check_restores_all_rows_without_reopening_a_connection(cx: &mut TestAppContext) {
    use crate::workspace::tests::ssh::{first, serve, wait};
    use rusterm_session::equipment::{
        Check,
        history::{Row, Snapshot},
        run_recorded,
    };
    let temp = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(serve(None, 1, None));
    let device = Device {
        ip: "127.0.0.1".parse().unwrap(),
        name: "Router".into(),
    };
    let mut profile = device.profile("test");
    profile.port = port;
    let profiles: Profiles = serde_json::from_value(serde_json::json!({
        "recent":[profile],"known":{(profile.endpoint()):pin},
        "accounts":[[profile.endpoint(),profile.user]]
    }))
    .unwrap();
    let history = Profiles::open_with_store(temp.path(), None)
        .unwrap()
        .writer
        .unwrap()
        .device_history()
        .unwrap();
    let mut rows = vec![Row {
        device,
        status: Status::Pending,
        updated: None,
    }];
    rows.extend((1..5000u32).map(|i| Row {
        device: Device {
            ip: std::net::Ipv4Addr::from(0xc0000200 + i).into(),
            name: format!("Узел {i}"),
        },
        status: if i == 4999 {
            Status::Uncertain(2)
        } else {
            Status::Checked
        },
        updated: None,
    }));
    let (updates, _receiver) = tokio::sync::mpsc::channel(8);
    let revision = rt
        .block_on(run_recorded(
            vec![Check::new(0, profile, &profiles).unwrap()],
            "test".into(),
            vec!["check".into()],
            updates,
            Default::default(),
            history,
            Snapshot {
                rows,
                revision: None,
            },
        ))
        .unwrap();
    let (view, handle) = first(
        cx,
        Profiles::open_with_store(temp.path(), None).unwrap(),
        &rt,
    );
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("equipment", cx);
        w.render_frame(cx);
        w.click("last-check", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| !v.equipment.importing);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let equipment = &view.read(cx).equipment;
        assert_eq!(equipment.revision.as_ref(), Some(&revision));
        assert_eq!(equipment.rows.len(), 5000);
        assert!(equipment.rows[0].updated.is_some());
        assert_eq!(equipment.rows[0].status, Status::ExecRejected(1));
        assert!(equipment.results.eligible == 0 && !equipment.running());
        assert!(equipment.commands.read(cx).value().is_empty());
        assert!(equipment.password.read(cx).value().is_empty());
        assert!(equipment.user.read(cx).value().is_empty());
        assert!(w.try_find(("device-ssh", 4999usize)).is_none());
        w.click("devices-issues", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).equipment.results.indices, [0, 4999]);
        assert!(w.find(("device-ssh", 4999usize)).visible());
    })
    .unwrap();
}

fn populate(e: &mut Equipment) {
    e.replace_devices((0..5000u32).map(|i| {
        (
            Device {
                ip: std::net::Ipv4Addr::from(0xc0000200 + i).into(),
                name: format!("={i:05}"),
            },
            if i % 2 == 0 {
                Status::Checked
            } else {
                Status::Offline
            },
        )
    }));
}

#[gpui_kit::test]
fn filter_export_and_live_updates_keep_the_original_device_ids(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::workspace::appearance::apply(crate::workspace::appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(480.)), |w, cx| {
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
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("devices.xlsx");
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |v, cx| {
            let e = &mut v.equipment;
            e.pass = Pass::start(5000);
            e.stop = Some(tokio_util::sync::CancellationToken::new());
            e.pass.observe(Status::Checked, std::time::Instant::now());
            assert!(e.background_progress().unwrap().ends_with("5000"));
            cx.notify();
        });
        w.render_frame(cx);
        assert!(w.find("new").bounds().right() <= px(580.));
        w.click("equipment", cx);
        view.update(cx, |v, _| {
            assert!(v.equipment.background_progress().is_none());
            v.equipment.finish(false);
        });
        view.update(cx, |v, cx| {
            populate(&mut v.equipment);
            cx.notify();
        });
        w.render_frame(cx);
        assert!(w.find("devices-checked").bounds().right() <= px(580.));
        w.click("devices-offline", cx);
        w.render_frame(cx);
        assert!(w.find(("device-ssh", 1usize)).visible());
        assert_eq!(view.read(cx).equipment.results.indices.len(), 2500);
        let far = ("device-ssh", 2005usize);
        assert!(w.find_all(far).is_empty());
        view.read(cx)
            .equipment
            .results
            .scroll
            .scroll_to_item_strict(1000, gpui_kit::ScrollStrategy::Top);
        w.render_frame(cx);
        let y = w.find(far).bounds().top();
        assert!(w.find_all(("device-ssh", 3usize)).is_empty());
        w.click("export-devices", cx);
        view.update(cx, |v, cx| {
            v.equipment.pass = Pass::start(1);
            v.device_update(1, Status::Checked, cx);
            assert_eq!(v.equipment.results.indices.len(), 2499);
        });
        w.render_frame(cx);
        assert_eq!(w.find(far).bounds().top(), y);
        assert_eq!(view.read(cx).equipment.results.indices[0], 3);
        assert_eq!(view.read(cx).equipment.results.checked, 2501);
        w.click("devices-issues", cx);
        assert_eq!(view.read(cx).equipment.results.filter, Filter::Issues);
        assert_eq!(view.read(cx).equipment.results.indices.len(), 0);
    })
    .unwrap();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(matches!(
            view.read(cx).equipment.export,
            Export::Saved(2500)
        ))
    });
    let exported = rusterm_session::equipment::import(&path).unwrap();
    assert_eq!(exported.len(), 2500);
    assert_eq!(exported[0].name, "=00001");
    assert_eq!(exported[2499].name, "=04999");

    cx.update(|cx| {
        view.update(cx, |v, _| {
            let e = &mut v.equipment;
            e.replace_devices(
                [
                    Status::Pending,
                    Status::Offline,
                    Status::Offline,
                    Status::Uncertain(1),
                    Status::Checked,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, status)| {
                    (
                        Device {
                            ip: std::net::Ipv4Addr::new(192, 0, 2, 1 + i as u8).into(),
                            name: format!("device-{i}"),
                        },
                        status,
                    )
                }),
            );
            let profiles: Vec<_> = [0, 1, 3, 4]
                .map(|i| e.rows[i].device.profile("test"))
                .into();
            let pins: std::collections::BTreeMap<_, _> = profiles
                .iter()
                .map(|p| (p.endpoint(), "local fixture"))
                .collect();
            let accounts: Vec<_> = profiles.iter().map(|p| (p.endpoint(), &p.user)).collect();
            let profiles: Profiles = serde_json::from_value(serde_json::json!({
                "recent": profiles, "known": pins, "accounts": accounts
            }))
            .unwrap();
            e.filter(Filter::Offline);
            let prepared = e.prepare_checks("test", &profiles);
            assert_eq!(prepared.len(), 1);
            assert_eq!(prepared[0].index, 1);
            assert_eq!(e.rows[0].status, Status::Pending);
            assert_eq!(e.rows[1].status, Status::Offline);
            assert_eq!(e.rows[2].status, Status::Untrusted);
            e.filter(Filter::Issues);
            assert!(e.prepare_checks("test", &profiles).is_empty());
            assert_eq!(e.rows[3].status, Status::Uncertain(1));
            e.filter(Filter::Checked);
            assert_eq!(e.results.eligible, 0);
        })
    });
}
