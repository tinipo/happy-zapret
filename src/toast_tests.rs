#[test]
fn meter_only_moves_towards_reports_and_resets_at_new_stages() {
    let start = Instant::now();
    let mut m = SmoothMeter::default();
    let mut sample = |t, raw, status: &str, motion| {
        m.advance(start + ms(t), start, raw, status, motion);
        m.value
    };
    assert_eq!(sample(0, 0, "", true), 0);
    assert_eq!(sample(20, 25, "", true), 0);
    let half = sample(140, 25, "", true);
    assert!(half > 1250 && half < 2500);
    assert_eq!(sample(140, 52, "", true), half);
    assert!(sample(220, 52, "", true) > half);
    assert_eq!(sample(380, 52, "", true), 5200);
    assert_eq!(sample(920, 52, "", true), 5200);
    assert_eq!(sample(950, 93, "", true), 5200);
    assert_eq!(sample(1200, 93, "", true), 9300);
    assert_eq!(sample(1220, 4, "подбор ×2 · 1 из 30", true), 0);
    assert_eq!(sample(1500, 4, "подбор ×2 · 1 из 30", true), 400);
    sample(1600, 82, "финал", true);
    assert_eq!(sample(1850, 76, "финал", true), 8200);
    sample(1900, 95, "резерв", true);
    assert_eq!(sample(2200, 89, "резерв", true), 9500);
    sample(2300, 100, "готово", true);
    assert!(sample(2539, 100, "готово", true) < 10000);
    assert_eq!(sample(2540, 100, "готово", true), 10000);
    assert_eq!(sample(2550, -1, "ошибка", true), 0);
    assert_eq!(sample(2600, 55, "", false), 5500);
    assert_eq!(sample(2600, 99, "возврат", true), 9900);
    assert_eq!(sample(2600, 98, "остановка", true), 9800);
    m.advance(start + ms(2700), start + ms(2700), 8, "", true);
    assert_eq!(m.value, 0);
}

#[test]
fn skipped_contest_start_does_not_restart_the_meter_twice() {
    let mut m = SmoothMeter::default();
    let now = Instant::now();
    m.advance(now, now, 6, "ALT12 · Проверка · 1 из 3", true);
    m.advance(now + ms(260), now, 8, "Подбор 2 из 14 · ALT5", true);
    assert_eq!(m.value, 600);
}

#[test]
fn quality_and_latency_share_a_timeline() {
    let mut a = app();
    a.terminal.color = PALETTE[3];
    for mini in [false, true] {
        let mut c = Canvas::scaled(912, 608, 1.);
        let width = if mini { 92 } else { 143 };
        for step in 0..=BAR_STEPS {
            let (x, y, _, _) = App::quality_bar(&c, mini, 79, step);
            let pixels = c.pixels();
            let start = (y * 912 + x) as usize;
            let filled = pixels[start..start + width]
                .iter()
                .filter(|v| **v != 56)
                .count();
            assert_eq!(
                filled,
                width * 79 * step as usize / (100 * BAR_STEPS as usize)
            );
        }
        c.start();
        a.look.motion = false;
        a.reveal = Instant::now();
        assert_eq!(a.reveal_step(), BAR_STEPS);
        a.render(&mut c, if mini { Compact } else { Main });
        let full = c.pixels();
        App::quality_bar(&c, mini, ProfileStats::new(&a.data).quality(), BAR_STEPS);
        assert!(full == c.pixels());
    }
}

#[test]
fn toast_motion_is_finite_and_obeys_effects_without_art() {
    let mut a = app();
    let now = Instant::now();
    a.appeared = now;
    a.toast = true;
    a.look.art = 3;
    a.look.animate_art = false;
    a.until = Some(now + ms(3000));
    a.progress = 40;
    a.tick_meter(now);
    assert_eq!(a.toast_opacity(now), 0);
    assert!(a.toast_phase(now + ms(100)).sweep.unwrap().flow == Flow::Forward);
    assert!(a.toast_phase(now + ms(500)).sweep.is_none());
    assert_eq!(a.toast_opacity(now + ms(500)), 255);
    a.progress = 100;
    a.tick_meter(now + ms(900));
    assert!(a.toast_phase(now + ms(1050)).plus > 0);
    a.tick_meter(now + ms(1400));
    assert_eq!(a.toast_phase(now + ms(1450)).plus, 0);
    assert!(a.toast_phase(now + ms(2800)).sweep.unwrap().flow == Flow::Back);
    a.look.motion = false;
    assert_eq!(a.toast_opacity(now + ms(2999)), 255);
    assert!(a.toast_phase(now + ms(2999)).sweep.is_none());
    a.progress = 90;
    a.tick_meter(now + ms(3000));
    assert_eq!(a.meter_value(), 9000);
    assert_eq!(a.effects_delay(1000, false), 1000);
    a.look.motion = true;
    a.progress = -1;
    a.tick_meter(now + ms(3001));
    assert_eq!(a.meter_value(), 0);
    assert!(a.terminal.toast_fx.completed.is_none());
    a.toast = false;
    assert_eq!(a.effects_delay(1000, false), 1000);
}

#[test]
fn toast_profile_transition_requires_a_confirmed_matching_report() {
    let mut a = app();
    a.profile.alt = "general (ALT12)".into();
    a.alt = "ALT8".into();
    a.watch_message("90\nALT3 · замена выполнена\nALT3|1|122|140|76");
    assert!(a.terminal.toast_fx.previous.is_none());
    a.watch_message("100\nALT3 · замена выполнена\nALT9|1|122|140|76");
    assert!(a.terminal.toast_fx.previous.is_none());
    a.watch_message("100\nALT5 · замена выполнена\nALT5|bad");
    assert!(a.terminal.toast_fx.previous.is_none());
    a.watch_message("100\nALT5 · замена выполнена\nALT5|1|122|140|76");
    assert_eq!(a.terminal.toast_fx.previous.as_deref(), Some("ALT12"));
    let changed = a.terminal.toast_fx.changed.unwrap();
    for i in 0..4 {
        assert_eq!(a.toast_phase(changed + ms(85 * i)).arrows, i as usize);
    }
    a.watch_message("-1\nошибка проверки\nпричина сбоя");
    assert!(a.terminal.toast_fx.previous.is_none());
    assert_eq!(
        a.notice.as_ref().unwrap()[2],
        "ошибка проверки\nпричина сбоя"
    );
}

#[test]
fn toast_bounds_and_paging() {
    let mut a = app();
    a.terminal.color = PALETTE[1];
    a.tg_status = "порт 1443 открыт  ·  внешних TCP: 17".into();
    a.timer = CheckTimer::Done(3687);
    a.look.art = 1;
    for scale in [0.75, 1., 1.25, 4. / 3., 1.5, 1.75, 2., 2.5] {
        let mut c = Canvas::scaled(448, 224, scale);
        a.toast = true;
        a.notice = None;
        a.status = "Подбор завершён".into();
        a.progress = 100;
        a.fresh_measurement = true;
        a.terminal.toast_fx.frame = ToastFrame {
            plus: 255,
            ..Default::default()
        };
        a.render(&mut c, Toast);
        assert!(c.clipped.is_empty(), "scale={scale}: {:?}", c.clipped);
        assert!(!c.expanded_toast, "normal result, scale={scale}");
        if scale == 1. {
            c.terminal_capture("toast-result-02")
        }
        a.status = "Не удалось проверить соединение · профиль сохранён · попробуйте позднее".into();
        a.progress = -1;
        a.render(&mut c, Toast);
        assert!(c.clipped.is_empty(), "scale={scale}: {:?}", c.clipped);
        if scale == 1. {
            c.terminal_capture("toast-double-02")
        }
        for (old, new) in [
            ("ALT12", "ALT5"),
            ("FAKE TLS AUTO ALT12", "FAKE TLS AUTO ALT15"),
        ] {
            a.switched_notice(old, new);
            a.terminal.toast_fx.frame = a.toast_phase(Instant::now() + ms(270));
            a.render(&mut c, Toast);
            assert!(c.clipped.is_empty(), "scale={scale}: {:?}", c.clipped);
            assert!(!c.expanded_toast);
            assert!(c
                .hit((120. * scale) as i32, (120. * scale) as i32)
                .is_empty());
            if scale == 1. {
                c.terminal_capture(if old == "ALT12" {
                    "toast-switch-02"
                } else {
                    "toast-compound-02"
                })
            }
        }
        let huge = format!(
            "{}\n{}\n{}",
            "ошибка проверки · повторите попытку ".repeat(9),
            "оченьдлинныйпуть".repeat(12),
            "последняя строка"
        );
        a.inform("проблемы с сетью", "проверка не завершена", &huge, 2500);
        let mut pages = 1;
        loop {
            a.render(&mut c, Toast);
            assert!(c.expanded_toast);
            assert!(a.terminal_animation(&c, Toast).is_none());
            assert!(c.clipped.is_empty(), "scale={scale}: {:?}", c.clipped);
            assert!(!c.hits.iter().any(|(_, id)| id == "open"));
            if !c.hits.iter().any(|(_, id)| id == "toast-next") {
                break;
            }
            assert!(!a.act(null_mut(), "toast-next").unwrap());
            pages += 1;
            assert!(pages < 10);
        }
        assert!(pages > 1);
        assert!(a.toast_page("toast-prev"));
        assert!(a.until.unwrap() >= Instant::now() + ms(10000));
        a.inform("отмена", "профиль сохранён", "", 2500);
        assert_eq!(a.terminal.toast_fx.page, 0);
        a.render(&mut c, Toast);
        assert!(!c.expanded_toast);
    }
}

#[test]
fn meter_partial_paint_matches_full_render() {
    let mut a = app();
    let now = Instant::now();
    a.terminal.color = PALETTE[2];
    a.tg_status = "Ожидание".into();
    a.status = "Проверка · 3 из 5".into();
    a.toast = true;
    a.timer = CheckTimer::Done(2);
    a.work = Some(thread::spawn(|| Ok(())));
    for scale in [0.75, 1., 1.25, 1.5, 1.75, 2.] {
        for page in [Toast, Main, Compact, Setup, Updates] {
            a.job = if page == Updates { "latest" } else { "check" }.into();
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            a.progress = 0;
            a.tick_meter(now);
            a.progress = 65;
            a.tick_meter(now);
            a.render(&mut c, page);
            for t in [40, 110, 220, 240] {
                a.tick_meter(now + ms(t));
                a.paint_meter(&c, page);
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                let patch = c.pixels();
                a.render(&mut c, page);
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                if let Some(i) = patch.iter().zip(c.pixels()).position(|(a, b)| *a != b) {
                    let stride = (w as f64 * scale).round() as usize;
                    panic!(
                        "partial paint mismatch at {scale}, {t}, page {} pixel {},{}",
                        page as u32,
                        i % stride,
                        i / stride
                    )
                }
            }
        }
    }
    a.work.take().unwrap().join().unwrap().unwrap();
}

#[cfg(feature = "motion-preview")]
#[test]
fn sample_stops_cleanly_and_restores_state() {
    let mut a = app();
    a.init_preview();
    let original = (a.status.clone(), a.data.clone(), a.alt.clone());
    let now = Instant::now();
    for stop in [1200, 4000, 6200, 10300, 12400] {
        a.start_preview(now, false);
        for t in [0, 200, 600, 3000, 5850, 9300, 12300]
            .into_iter()
            .filter(|t| *t <= stop)
        {
            a.tick_preview(now + ms(t));
            assert!(a.work.is_none());
        }
        if stop < 12300 {
            a.preview_action("dismiss").unwrap();
        }
        assert!(!a.toast && !a.preview_playing());
        assert_eq!(
            (&a.status, &a.data, &a.alt),
            (&original.0, &original.1, &original.2)
        );
    }
}

#[cfg(feature = "motion-preview")]
#[test]
fn check_button_shows_determinate_progress_without_switching() {
    let mut a = app();
    a.init_preview();
    a.preview_action("check").unwrap();
    let now = Instant::now();
    for t in [0, 600, 1180, 2000, 2850] {
        a.tick_preview(now + ms(t));
        a.tick_meter(now + ms(t));
        assert!(a.work.is_none() && a.toast && a.preview_checking());
        assert_eq!(a.primary_task().1, "preview-cancel");
        assert!(a.meter_area(Main).is_some() && a.meter_area(Compact).is_some());
        for page in [Main, Compact] {
            let (w, h) = page.size();
            let mut canvas = Canvas::scaled(w, h, 1.);
            a.render(&mut canvas, page);
            assert!(canvas.clipped.is_empty(), "t={t} {:?}", canvas.clipped);
        }
    }
    a.tick_preview(now + ms(3100));
    assert!(a.toast && !a.preview_checking());
    a.tick_preview(now + ms(6400));
    assert!(!a.toast && !a.preview_playing());
    a.preview_action("check").unwrap();
    a.preview_action("preview-cancel").unwrap();
    assert!(!a.toast && !a.preview_playing());
}

#[cfg(feature = "motion-preview")]
#[test]
#[ignore = "render synthetic preview at 25 fps"]
fn toast_motion_demo() {
    let mut a = app();
    a.init_preview();
    let start = Instant::now();
    let mut c = Canvas::scaled(448, 224, 1.);
    fs::create_dir_all("target/toast02").unwrap();
    a.start_preview(start, false);
    let mut shown = false;
    for (i, t) in (0..12400).step_by(40).enumerate() {
        let now = start + ms(t);
        a.tick_preview(now);
        a.tick_meter(now);
        a.art_time = t as f64 / 1000.;
        if a.toast {
            if !shown {
                a.appeared = now;
            }
            if t < 3000 {
                a.timer = CheckTimer::Done(t / 1000);
            }
            a.terminal.toast_fx.frame = a.toast_phase(now);
            a.render(&mut c, Toast);
            assert!(c.clipped.is_empty(), "t={t}: {:?}", c.clipped);
        } else {
            c.start();
        }
        shown = a.toast;
        c.preview_opacity(
            &format!("toast02/{i:03}-04"),
            a.alpha(),
            if shown { a.toast_opacity(now) } else { 0 },
        );
    }
}
