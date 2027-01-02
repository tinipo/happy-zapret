#[test]
fn start_check_and_monitor_actions_match_the_actual_state() {
    let mut a = app();
    assert_eq!(a.primary_task().1, "check");
    a.terminal.stopped = true;
    assert_eq!(a.primary_task().1, "start-check");
    a.terminal.controls.paused = true;
    assert_eq!(a.primary_task().1, "resume");
    a.terminal.controls.paused = false;
    a.terminal.stopped = false;
    a.terminal.unknown = true;
    assert_eq!(a.primary_task().1, "diag");
    a.job = "watch".into();
    assert!(a.primary_task().1.is_empty());
    a.work = Some(thread::spawn(|| Ok(())));
    let mut c = Canvas::scaled(912, 608, 1.);
    a.render(&mut c, Main);
    for id in [
        "details",
        "history",
        "diag",
        "monitor",
        "selection",
        "service",
        "updates",
    ] {
        assert!(
            c.hits.iter().any(|(_, v)| v == id) && !a.action_blocked(id),
            "{id}"
        );
    }
    for id in ["pick0", "scan", "svc-apply", "diagnose"] {
        assert!(a.action_blocked(id));
    }
    a.work.take().unwrap().join().unwrap().unwrap();
    a.job = "service-ui".into();
    assert!(a.primary_task().1.is_empty());
    a.job.clear();
    a.terminal.offline = true;
    for (id, page) in [
        ("service", Service),
        ("filters", Service),
        ("selection", Selection),
        ("monitor", Monitor),
        ("close", Selection),
        ("close", Service),
        ("close", Main),
    ] {
        a.act(null_mut(), id).unwrap();
        assert!(a.page == page, "{id}");
        assert!(a.work.is_none() && a.terminal.controls.loading.is_none());
    }
}
#[test]
fn login_update_notification_waits_for_the_connection_notice() {
    let mut a = app();
    a.toast = true;
    a.terminal.controls.notify_zap = true;
    a.terminal.controls.signalled_zap = true;
    a.terminal.upgrade_zap = true;
    a.terminal.zap_status = "доступна 2.0.1".into();
    a.poll_service();
    assert!(a.notice.is_none() && a.terminal.controls.signalled_zap);
    a.toast = false;
    a.poll_service();
    assert!(a.toast && a.login.notice && !a.terminal.controls.signalled_zap);
    assert!(a.work.is_none());
    assert_eq!(a.notice.unwrap()[1], "доступна 2.0.1");
}

#[test]
fn hidden_pool_is_available_on_main_and_selection_only() {
    let mut a = app();
    a.pool = Pool::example();
    assert_eq!(a.pool.hidden_count(), 3);
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        for mode in [Background::Blur, Background::Black] {
            a.look.background = mode;
            c.hot = "clear_pool".into();
            for (page, x, y) in [(Main, 820., 582.), (Selection, 742., 575.)] {
                a.page = page;
                a.render(&mut c, page);
                assert!(c.clipped.is_empty(), "{:?}", c.clipped);
                assert_eq!(c.hits.iter().filter(|(_, key)| key == "clear_pool").count(), 1);
                assert_eq!(c.hit((x * scale) as i32, (y * scale) as i32), "clear_pool");
                assert!(c.hits.iter().all(|(_, key)| key != "tray-menu"));
            }
            for page in [Service, Settings, Monitor, Updates] {
                a.page = page;
                a.render(&mut c, page);
                assert!(c.hits.iter().all(|(_, key)| key != "clear_pool"));
            }
            let (w, h) = Compact.size();
            let mut mini = Canvas::scaled(w, h, scale);
            a.page = Compact;
            a.render(&mut mini, Compact);
            assert!(mini.hits.iter().all(|(_, key)| key != "tray-menu" && key != "clear_pool"));
            assert_eq!(mini.hit((195. * scale) as i32, (24. * scale) as i32), "expand");
        }
    }
}

#[test]
fn hidden_pool_focus_respects_current_page_and_work_and_resets_only_on_success() {
    let mut a = app();
    a.pool = Pool::example();
    let mut c = Canvas::scaled(912, 608, 1.);
    for (page, x, y) in [(Main, 820, 582), (Selection, 742, 575)] {
        a.page = page;
        a.terminal.offline = true;
        a.render(&mut c, page);
        assert!(c.hit(x, y).is_empty());
        a.terminal.offline = false;
        a.render(&mut c, page);
        let mut keys = Keyboard::default();
        for _ in 0..c.hits.len() {
            keys.advance(&a, &mut c, false);
            if c.hot == "clear_pool" { break; }
        }
        assert_eq!(keys.action(&a, &c, VK_RETURN, false).as_deref(), Some("clear_pool"));
        assert_eq!(keys.action(&a, &c, VK_SPACE, true), None);
        let press = Target::at(&c, page, x, y).unwrap();
        a.job = "watch".into();
        a.work = Some(thread::spawn(|| Ok(())));
        assert_eq!(keys.action(&a, &c, VK_RETURN, false), None);
        a.render(&mut c, page);
        assert!(c.hit(x, y).is_empty() && a.action_blocked("clear_pool"));
        assert!(!press.release(&c, page, x, y, true));
        a.work.take().unwrap().join().unwrap().unwrap();
        a.job.clear();
    }
    a.page = Main;
    a.job = "clear_pool".into();
    assert!(a.primary_task().1.is_empty());
    a.progress = -1;
    a.refresh_selection_pool();
    assert_eq!(a.pool.hidden_count(), 3);
    a.progress = 100;
    a.refresh_selection_pool();
    assert_eq!(a.pool.hidden_count(), 0);
}

#[test]
fn filter_states_have_no_duplicate_action_and_previews_require_consent() {
    let mut a = app();
    a.page = Service;
    a.terminal.controls.service = service_ui_ops::Settings {
        game: "udp".into(),
        ws: "ws-disorder".into(),
        ip: "по списку · 33336".into(),
        hosts_undo: true,
        undo: true,
        state: "f".repeat(64),
    };
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        a.terminal.controls.filters = true;
        a.render(&mut c, Service);
        assert!(c.clipped.is_empty(), "{:?}", c.clipped);
        for id in [
            "svc-game-udp",
            "svc-yt-ws-disorder",
            "svc-ip-list",
            "svc-apply",
        ] {
            assert!(!c.hits.iter().any(|(_, v)| v == id), "{id}");
        }
        for id in [
            "svc-game-tcp",
            "svc-yt-ws-fake",
            "svc-ip-none",
            "svc-previous",
        ] {
            assert_eq!(c.hits.iter().filter(|(_, v)| v == id).count(), 1, "{id}");
        }
        a.terminal.controls.filters = false;
        for op in ["hosts", "ip-update"] {
            a.terminal.controls.approval = Some((op, "0".repeat(64)));
            a.terminal.controls.hint =
                "Добавить 1000 · конфликтов 100 · исключено 10 · открыт Блокнот".into();
            a.render(&mut c, Service);
            assert!(c.clipped.is_empty(), "{:?}", c.clipped);
            for (r, id) in &c.hits {
                if !id.is_empty() {
                    assert_eq!(c.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2), *id);
                }
            }
            assert!(c.hits.iter().any(|(_, id)| id == "svc-apply"));
            assert!(!c.hits.iter().any(|(_, id)| id == "svc-previous"));
            a.controls_action("svc-dismiss").unwrap();
            assert!(a.terminal.controls.approval.is_none() && a.work.is_none());
        }
    }
}
