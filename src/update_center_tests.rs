#[test]
fn update_choices_persist_and_scope_manual_checks() -> Result<()> {
    let dir = env::temp_dir().join(format!("hz-components-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&dir)?;
    let mut a = app();
    a.load_update_choices(&dir);
    assert_eq!(a.update_choices(), [false; 3]);
    let proxy = a.tg_start;
    for mask in 0..8 {
        let expected = [1, 2, 4].map(|bit| mask & bit != 0);
        for (i, key) in UPDATE_SWITCHES.iter().enumerate() {
            if a.update_choices()[i] != expected[i] {
                a.toggle_update(key, &dir)?;
            }
        }
        let mut reloaded = app();
        reloaded.load_update_choices(&dir);
        assert_eq!(expected, reloaded.update_choices());
        assert_eq!(
            reloaded.requested_updates("check-all"),
            if mask == 0 { [true; 3] } else { expected }
        );
        for (i, id) in UPDATE_CHECKS.iter().enumerate() {
            assert_eq!(reloaded.requested_updates(id), [0, 1, 2].map(|n| n == i));
        }
        assert_eq!(a.tg_start, proxy);
    }
    assert!(a.toggle_update("tg-notify", &dir.join("missing")).is_err());
    assert_eq!(a.update_choices(), [true; 3]);
    for name in UPDATE_FILES {
        fs::remove_file(dir.join(name))?;
    }
    fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn unified_updates_show_one_action_per_component_at_each_scale() {
    let mut a = app();
    a.auto_update = true;
    a.terminal.controls.notify_zap = true;
    a.terminal.controls.notify_tg = true;
    a.tg_version = "v1.12.0".into();
    a.version = "2.0.0".into();
    a.page = Updates;
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        for page in [Service, Settings] {
            a.render(&mut c, page);
            assert!(!c
                .hits
                .iter()
                .any(|(_, id)| UPDATE_SWITCHES.contains(&id.as_str()) || id == "updates"));
        }
        a.terminal.upgrade_tg = None;
        a.terminal.upgrade_zap = false;
        a.release = None;
        a.render(&mut c, Updates);
        for id in UPDATE_CHECKS {
            assert_eq!(c.hits.iter().filter(|(_, key)| key == id).count(), 1);
        }
        a.release = Some("v9.0.0".into());
        a.terminal.upgrade_tg = Some("1.13.0".into());
        a.terminal.upgrade_zap = true;
        a.terminal.app_status = "доступна v9.0.0".into();
        a.terminal.zap_status = "доступна 2.0.1".into();
        a.terminal.tg_status = "доступна 1.13.0".into();
        a.render(&mut c, Updates);
        assert!(c.clipped.is_empty(), "scale={scale} {:?}", c.clipped);
        for id in UPDATE_SWITCHES
            .into_iter()
            .chain(["check-all", "self", "latest", "update-tg"])
        {
            assert_eq!(
                c.hits.iter().filter(|(_, key)| key == id).count(),
                1,
                "{id}"
            );
        }
        assert!(c.hits.iter().any(|(_, id)| id == "paste"));
        a.hash = "a".repeat(64);
        a.render(&mut c, Updates);
        assert!(c.hits.iter().any(|(_, id)| id == "local"));
        a.render(&mut c, Main);
        assert!(c.clipped.is_empty(), "scale={scale} {:?}", c.clipped);
        assert_eq!(c.hits.iter().filter(|(_, key)| key == "updates").count(), 1);
        assert!(!c
            .hits
            .iter()
            .any(|(_, key)| matches!(key.as_str(), "self" | "releases" | "later")));
    }
}

#[test]
fn tg_update_is_a_notice_until_explicit_consent() {
    let mut a = app();
    a.terminal.controls.notify_tg = true;
    a.terminal.controls.signalled_tg = true;
    a.terminal.tg_check = Some(thread::spawn(|| Ok("1.13.0".into())));
    let start = Instant::now();
    while a.terminal.tg_check.is_some() {
        assert!(start.elapsed() < ms(3000));
        thread::sleep(ms(5));
        a.terminal.poll();
    }
    assert_eq!(a.terminal.upgrade_tg.as_deref(), Some("1.13.0"));
    a.toast = false;
    a.poll_service();
    assert!(a.toast && a.login.notice && a.work.is_none());
    assert_eq!(a.notice.as_ref().unwrap()[1], "доступна 1.13.0");
    assert!(!a.terminal.controls.signalled_tg);
    a.auto_pending = true;
    a.auto_update = true;
    a.release = Some("v9.0.0".into());
    a.poll();
    assert!(a.work.is_none() && !a.auto_pending);
}

#[test]
fn incomplete_update_cannot_report_success() {
    let mut a = app();
    for (job, index) in [("self", 0), ("latest", 1), ("update-tg", 2)] {
        a.job = job.into();
        a.progress = 85;
        a.finish_component_update();
        assert_eq!(a.progress, -1);
        assert!(a.terminal.update_errors[index].as_deref().unwrap().contains("85%"));
        let status = [&a.terminal.app_status, &a.terminal.zap_status, &a.terminal.tg_status];
        assert_eq!(status[index], "ошибка обновления");
    }
}

#[test]
fn update_cancel_keeps_retry_and_import_discards_stale_zapret() {
    let mut a = app();
    a.job = "update-tg".into();
    a.progress = 100;
    a.status = PROXY_DECLINED.into();
    a.terminal.upgrade_tg = Some("1.13.0".into());
    a.finish_component_update();
    assert_eq!(a.terminal.tg_status, "обновление отменено");
    assert_eq!(a.terminal.upgrade_tg.as_deref(), Some("1.13.0"));
    a.version = "1.99.0".into();
    a.terminal.upgrade_zap = true;
    a.job = "latest".into();
    a.status = ZAP_DECLINED.into();
    a.finish_component_update();
    assert_eq!(a.terminal.zap_status, "обновление отменено");
    assert!(a.terminal.upgrade_zap);
    a.terminal.zap_status = "доступна 2.0.0".into();
    a.terminal.zap_check = Some(thread::spawn(|| Ok("2.0.0".into())));
    a.sync_zap_version("2.0.1".into());
    a.terminal.poll();
    assert!(
        !a.terminal.upgrade_zap
            && a.terminal.zap_check.is_none()
            && a.terminal.zap_status.is_empty()
    );
}
