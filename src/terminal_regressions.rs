#[test]
fn hover_is_continuous_across_metric_dividers_and_sample_gaps() {
    let mut a = app();
    for scale in [1., 1.25, 4. / 3., 1.5, 1.75, 2.] {
        let px = |n: i32| (n as f64 * scale).round() as i32;
        for (page, left, cell, y) in [(Main, 34, 281, 300), (Compact, 18, 131, 181)] {
            a.page = page;
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            a.render(&mut c, page);
            for i in 0..3 {
                let from = px(left + cell * i);
                let to = px(left + cell * (i + 1));
                let expected = format!("metric-open{i}");
                for x in from..to {
                    assert_eq!(c.hit(x, px(y)), expected, "metric scale={scale} x={x}");
                }
            }
            assert!(c.hit(px(left) - 1, px(y)).is_empty());
            assert!(c.hit(px(left + cell * 3), px(y)).is_empty());
            if page != Main {
                continue;
            }
            for n in [1, 3, 5, 10, 20] {
                for lane in &mut a.data[..3] {
                    *lane = (0..n).map(|j| if j == 2 { -1 } else { 72 }).collect();
                }
                a.render(&mut c, Main);
                let from = px(left);
                let to = px(left + 3 * cell);
                let forward: Vec<_> = (from..to).map(|x| c.hit(x, px(346))).collect();
                let mut stops = forward.clone();
                stops.dedup();
                let expected: Vec<_> = (0..3)
                    .flat_map(|i| (0..n).map(move |j| format!("bar{i}:{j}")))
                    .collect();
                assert_eq!(stops, expected, "samples={n} scale={scale}");
                for (idx, x) in (from..to).enumerate().rev() {
                    assert_eq!(c.hit(x, px(329)), forward[idx]);
                    assert_eq!(c.hit(x, px(360) - 1), forward[idx]);
                }
                assert!(c.hit(px(315), px(362)).is_empty());
            }
        }
    }
}

#[test]
fn latency_is_readable_at_every_step_and_scale() {
    assert_eq!(
        [0, 5, 10, 20, 40, 70, 100, 140].map(|n| latency_height(n, 140)),
        [1, 1, 2, 4, 8, 14, 20, 28]
    );
    assert_eq!(latency_height(i32::MAX, i32::MAX), 28);
    for scale in [1., 1.25, 1.5, 2.] {
        let mut c = Canvas::scaled(271, 48, scale);
        let stride = (271.0 * scale).round() as usize;
        for count in [1, 3, 5, 10] {
            let mut first = None;
            let mut final_ink = 0;
            for step in 0..=BAR_STEPS {
                c.start();
                for j in 0..count {
                    let x = 7 + 244 * j / count;
                    let width = 244 * (j + 1) / count - 244 * j / count - 3;
                    latency_bar(
                        &c,
                        x,
                        40,
                        width,
                        latency_height((j + 1) * 20, count * 20),
                        198,
                        step,
                    );
                }
                let buf = c.pixels();
                let silhouette = buf.iter().map(|&v| v != 0).collect::<Vec<_>>();
                assert!(!silhouette[..stride * 10].iter().any(|v| *v));
                assert!(
                    first.get_or_insert_with(|| silhouette.clone()) == &silhouette,
                    "changed height or footprint: {scale}, {count}, {step}"
                );
                let ink = buf.iter().map(|&v| v as u64).sum::<u64>();
                assert!(ink >= final_ink && ink > 0);
                final_ink = ink;
                if step == BAR_STEPS {
                    assert!(buf.iter().all(|v| *v == 0 || *v == 198));
                }
            }
        }
    }
}

#[test]
fn wide_columns_rise_from_the_bottom_without_horizontal_motion() {
    let mut c = Canvas::scaled(78, 28, 1.);
    for step in 0..=BAR_STEPS {
        c.start();
        latency_bar(&c, 0, 28, 78, 28, 198, step);
        let buf = c.pixels();
        let rows: Vec<_> = buf
            .as_chunks::<78>().0.iter()
            .map(|row| {
                assert!(row.iter().all(|&v| v == row[0]));
                row[0]
            })
            .collect();
        assert!(rows.windows(2).all(|pair| pair[0] <= pair[1]));
        if step == 14 {
            assert!(rows[..14].iter().all(|&v| v < 198));
            assert!(rows[14..].iter().all(|&v| v == 198));
        }
    }
}

#[test]
fn all_columns_move_at_one_speed_and_stop_independently() {
    let heights = [1, 2, 4, 7, 14, 21, 27, 28];
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(80, 28, scale);
        let stride = (80.0 * scale).round() as usize;
        let bottom = (28.0 * scale).round() as usize;
        for t in (0..=400).step_by(5) {
            let level = bar_level(ms(t));
            assert_eq!(level, (t * 28 / 400) as i32);
            c.start();
            for (i, &height) in heights.iter().enumerate() {
                latency_bar(&c, 10 * i as i32, 28, 8, height, 198, level);
            }
            let pixels = c.pixels();
            for (i, &h) in heights.iter().enumerate() {
                let x = ((i * 10 + 3) as f64 * scale).round() as usize;
                let lit = (0..bottom)
                    .filter(|&y| pixels[y * stride + x] == 198)
                    .count();
                assert_eq!(
                    lit,
                    bottom - ((28 - h.min(level)) as f64 * scale).round() as usize,
                    "time {t} height {h} scale {scale}"
                );
            }
        }
    }
    assert_eq!(
        [100, 200, 300, 400, 2000].map(|t| bar_level(ms(t))),
        [7, 14, 21, 28, 28]
    );
}

#[test]
fn incremental_graphics_match_clean_frames() {
    let mut a = app();
    a.look.animate_art = true;
    for art in [0, 1] {
        a.look.art = art;
        for (page, zoom) in [
            (Main, false),
            (Main, true),
            (Settings, false),
            (Settings, true),
            (Compact, false),
            (Toast, false),
        ] {
            a.page = page;
            a.terminal.zoom = zoom;
            let (w, h) = page.size();
            for scale in [1., 1.25, 1.5, 2.] {
                let mut patch = Canvas::scaled(w, h, scale);
                let mut fresh = Canvas::scaled(w, h, scale);
                a.art_time = 0.;
                a.frame = 0;
                a.render(&mut patch, page);
                let hits = patch.hits.len();
                a.art_time = 0.75;
                a.frame = 3;
                a.terminal_animation(&patch, page).unwrap();
                if zoom {
                    a.frame_counter(&mut patch);
                } else if page == Main {
                    for step in 0..=BAR_STEPS {
                        a.terminal_bars(&mut patch, false, step);
                    }
                }
                assert_eq!(patch.hits.len(), hits);
                a.render(&mut fresh, page);
                if a.has_clock(page) {
                    for c in [&mut fresh, &mut patch] {
                        App::draw_clock(c, "27.12 10:40:22");
                    }
                }
                let x = patch.pixels();
                let y = fresh.pixels();
                let mismatch = x.iter().zip(&y).position(|(a, b)| a != b);
                assert!(
                    mismatch.is_none(),
                    "art {art} page {} zoom {zoom} scale {scale} pixel {mismatch:?}",
                    page as u32
                );
            }
        }
    }
}

#[test]
fn option_and_timer_patches_match_final_frames() {
    let mut a = app();
    a.look.art = 1;
    a.look.background = Background::Blur;
    a.search.width = 4;
    for scale in [1., 1.25, 4./3., 1.5, 2.] {
        for (page, zoom, id) in [
            (Selection, false, "threads4"),
            (Main, true, "art1"),
            (Settings, false, "threads4"),
            (Settings, false, "compact"),
            (Settings, false, "art-motion"),
            (Settings, false, "color-0"),
            (Updates, false, "auto_update"),
            (Updates, false, "zap-notify"),
            (Updates, false, "tg-notify"),
            (Settings, false, "bg-blur"),
            (Settings, false, "art1"),
            (Settings, false, "tg_start"),
            (Settings, false, "monitor"),
            (Compact, false, ""),
        ] {
            a.page = page;
            a.terminal.zoom = zoom;
            let (w, h) = page.size();
            let mut patch = Canvas::scaled(w, h, scale);
            let mut fresh = Canvas::scaled(w, h, scale);
            a.terminal.changing = id.to_string();
            a.timer = CheckTimer::Done(3599);
            patch.hot = id.to_string();
            fresh.hot = id.to_string();
            a.terminal.effect = Some(Instant::now());
            a.render(&mut patch, page);
            let hits = patch.hits.len();
            a.terminal.effect = None;
            if !id.is_empty() {
                assert!(a.patch_option(&mut patch, page).is_some());
            }
            assert_eq!(hits, patch.hits.len());
            a.timer = CheckTimer::Done(3600);
            if !zoom && matches!(page, Main | Compact) {
                let (x, y) = if page == Compact {
                    (412, 225)
                } else {
                    (486, 396)
                };
                App::terminal_timer(&mut patch, x, y, 3600);
            }
            a.render(&mut fresh, page);
            if a.has_clock(page) {
                for c in [&mut fresh, &mut patch] {
                    App::draw_clock(c, "27.12 10:40:22");
                }
            }
            let x = patch.frame_pixels(a.alpha());
            let y = fresh.frame_pixels(a.alpha());
            let mismatch = x.iter().zip(&y).position(|(a, b)| a != b);
            assert!(
                mismatch.is_none(),
                "option {id} zoom {zoom} scale {scale} pixel {mismatch:?}"
            );
        }
    }
}

#[test]
fn artwork_and_effects_are_independent() {
    let mut a = app();
    let mut c = Canvas::scaled(912, 608, 1.);
    a.look.art = 1;
    a.art_time = 1.;
    for motion in [false, true] {
        for animate_art in [false, true] {
            a.look.motion = motion;
            a.look.animate_art = animate_art;
            a.reveal = Instant::now();
            let saved = Look::parse(&a.look.encode());
            assert_eq!((saved.motion, saved.animate_art), (motion, animate_art));
            assert_eq!(a.art_index() == 12, animate_art);
            assert_eq!(a.reveal_step() < BAR_STEPS, motion);
            assert_eq!(a.terminal_animation(&c, Main).is_some(), animate_art);
            a.render(&mut c, Settings);
            assert_eq!(c.hit(600, 280), "art-motion");
            assert_eq!(c.hit(221, 360), "motion");
        }
    }
    for flag in [0, 1] {
        let old = Look::parse(&format!("65 65 1 0 {flag} v2"));
        assert_eq!((old.motion, old.animate_art), (flag == 1, flag == 1));
    }
}

#[test]
fn examples_for_latency_review() {
    if env::var_os("HZ_BAR_PREVIEW").is_none() {
        return;
    }
    let mut a = app();
    a.look.art = 1;
    a.art = None;
    a.timer = CheckTimer::Done(14);
    a.when = "27.12 10:40:22".into();
    a.page = Main;
    let mut c = Canvas::scaled(912, 608, 1.);
    fs::create_dir_all("target/ui-review").unwrap();
    for (i,payload) in [
        "ALT13|3|175,410,262|315,144,234|84,65,112",
        "ALT13|5|267,375,150,318,255|202,175,264,165,94|63,106,82,52,92",
        "ALT13|10|208,184,211,240,153,264,202,234,140,159|117,143,163,95,206,117,185,76,108,149|89,52,79,56,132,88,42,59,96,60",
    ].iter().enumerate(){
        a.data=parse(payload);
        for frame in 0..=10 {
            a.art_time=0.25+i as f64+frame as f64/25.;
            a.reveal=Instant::now()-ms(frame as u64*40);
            a.render(&mut c,Main);
            App::draw_clock(&mut c,"27.12 10:40:22");
            c.terminal_capture(&format!("ui-review/bars-{i}-{frame:02}"));
        }
    }
    a.page = Settings;
    a.look.motion = false;
    a.look.animate_art = true;
    a.render(&mut c, Settings);
    c.terminal_capture("ui-review/r3-settings");
}

#[test]
fn installer_can_choose_download_or_preserve_profile_without_running_setup() {
    let mut a = App::new(true);
    a.start_terminal();
    assert!(a.terminal.enabled && !a.terminal.offline && a.page == Setup);
    let mut c = Canvas::scaled(912, 608, 1.);
    a.render(&mut c, Setup);
    assert_eq!(c.hit(784, 294), "folders");
    assert_eq!(c.hit(124, 384), "auto");
    assert_eq!(c.hit(704, 571), "install");
    let before = a.auto;
    a.act(null_mut(), "auto").unwrap();
    assert_eq!(a.auto, !before);
    a.choice = r"C:\example\zapret".into();
    a.act(null_mut(), "folders").unwrap();
    assert!(a.page == Folders);
    a.render(&mut c, Folders);
    assert_eq!(c.hit(350, 565), "download");
    a.act(null_mut(), "close").unwrap();
    assert!(a.page == Setup && !a.choice.is_empty());
    a.page = Folders;
    a.act(null_mut(), "download").unwrap();
    assert!(a.page == Setup && a.choice.is_empty() && a.work.is_none());
    a.setup = false;
    a.render(&mut c, Folders);
    assert!(!c.hits.iter().any(|(_, id)| id == "download"));
}

#[test]
fn newest_visual_preferences_win_without_modifying_existing_files() -> Result<()> {
    let dir = env::temp_dir().join(format!("hz-style-{}", stamp()));
    fs::create_dir(&dir)?;
    for (stable, preview) in [
        (LOOK_FILE, "preview-look.txt"),
        (LEGACY_BACKGROUND, LEGACY_PREVIEW),
        (ACCENT_FILE, "preview-accent.txt"),
    ] {
        let current = dir.join(stable);
        let old = dir.join(preview);
        let selected = || look_path(&dir, stable, preview);
        assert_eq!(selected(), current);
        fs::write(&current, "stable")?;
        assert_eq!(selected(), current);
        let earlier = SystemTime::now() - Duration::from_secs(60);
        let set_earlier = |p: &Path| {
            fs::OpenOptions::new()
                .write(true)
                .open(p)?
                .set_modified(earlier)
        };
        set_earlier(&current)?;
        fs::write(&old, "preview")?;
        assert_eq!(selected(), old);
        atomic(current.clone(), "changed")?;
        set_earlier(&old)?;
        assert_eq!(selected(), current);
        assert_eq!(read(old), "preview");
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn release_screens() {
    let mut a = app();
    a.look.art = 1;
    a.art = None;
    a.auto = true;
    a.auto_update = false;
    a.look.background = Background::Blur;
    a.search = search::Settings {
        width: 2,
        enabled: false,
        auto: false,
    };
    a.tg_start = true;
    a.not_started.clear();
    a.art_time = 0.5;
    a.when = "27.12 10:40:22".into();
    a.timer = CheckTimer::Done(14);
    a.tg_status = "Порт 1443 открыт".into();
    a.tg_version = "v1.12.0".into();
    a.version = "2.0.0".into();
    a.data = parse("ALT13|5|100,240,128,175,195|128,98,214,106,144|98,60,112,96,60|180|138");
    a.status = format!("{} · {}", a.alt, grade(&a.data));
    a.choice = r"C:\Program Files\happy zapret\zapret".into();
    a.history_stamp = "последнее сравнение  /  27.12 10:39:42".into();
    a.pool = Pool::default();
    a.rows = vec![
        (a.alt.clone(), a.data.clone()),
        (
            "ALT5".into(),
            parse("ALT5|5|245,230,218,276,345|108,125,158,115,153|89,102,118,92,111|230|115"),
        ),
        (
            "EXP".into(),
            parse("EXP|5|360,313,327,326,337|236,155,213,185,173|111,101,132,110,97|206|127"),
        ),
    ];
    for n in 1..=10 {
        if n != 5 {
            a.rows.push((format!("ALT{n}"), Series::default()));
        }
    }
    fs::create_dir_all("target/release-screens").unwrap();
    for (page, name) in [
        (Main, "main"),
        (Compact, "compact"),
        (Toast, "notification"),
        (Settings, "settings"),
        (Details, "details"),
        (Table, "compare"),
        (Updates, "update"),
        (Main, "notice"),
        (Setup, "installer"),
    ] {
        if name == "notice" {
            a.release = Some("v2.7.1".into());
        } else if page == Setup {
            a.setup = true;
            a.progress = 0;
            a.release = None;
        }
        a.page = page;
        let (w, h) = page.size();
        let mut c = Canvas::scaled(w, h, 1.);
        a.render(&mut c, page);
        if a.has_clock(page) {
            App::draw_clock(&mut c, "27.12 10:40:22");
        }
        c.terminal_capture(&format!("release-screens/{name}"));
    }
}

#[test]
fn preview_examples_for_review() {
    let mut a = app();
    a.look.art = 1;
    a.art = None;
    a.terminal.stopped = false;
    a.terminal.unknown = false;
    a.when = "27.12 10:40:22".into();
    a.timer = CheckTimer::Done(14);
    a.fresh_measurement = true;
    a.status = "ALT13 · Подбор завершён".into();
    a.data = parse("ALT13|5|100,240,128,175,195|128,98,214,106,144|98,60,112,96,60");
    let mut c = Canvas::scaled(912, 608, 1.);
    fs::create_dir_all("target/ui-review").unwrap();
    let shot = |a: &App, c: &mut Canvas, name: &str| {
        a.render(c, a.page);
        if a.has_clock(a.page) {
            App::draw_clock(c, "27.12 10:40:22");
        }
        c.terminal_capture(&format!("ui-review/{name}"));
    };
    for frame in 0..36 {
        a.page = Main;
        a.art_time = frame as f64 / 12.;
        a.reveal = Instant::now() - ms(frame * 80);
        if frame == 10 {
            a.search.width = 4;
            a.terminal.changing = "threads4".into();
        }
        if frame >= 10 {
            a.terminal.effect = Some(Instant::now() - ms((frame - 10) * 80));
        }
        if frame == 17 {
            a.terminal.pending = Some(Confirmation {
                action: "scan".into(),
                count: 13,
                armed: Instant::now(),
            });
        }
        if frame == 31 {
            a.terminal.pending = None;
        }
        shot(&a, &mut c, &format!("frame-{frame:02}"));
    }
    a.page = Updates;
    a.terminal.app_status = "github · http 429".into();
    a.terminal.update_errors[0] = Some(
        "happy zapret · github · http 429\nСлишком много запросов. Повторите проверку позже."
            .into(),
    );
    shot(&a, &mut c, "updates");
    a.terminal.show_error(
        "не запущен ALT4 · подбор отменён\nошибка восстановления · запущена другая копия zapret"
            .into(),
    );
    a.terminal.stopped = true;
    a.page = Main;
    shot(&a, &mut c, "error");
    a.terminal.message = None;
    a.terminal.stopped = false;
    a.page = Details;
    shot(&a, &mut c, "details");
    a.page = Diag;
    shot(&a, &mut c, "diagnostics");
    a.page = Folders;
    a.dirs = vec![P::from(r"C:\Program Files\happy zapret\zapret")];
    shot(&a, &mut c, "folders");
    a.page = Compact;
    shot(&a, &mut Canvas::scaled(430, 322, 1.), "mini");
    a.page = Toast;
    shot(&a, &mut Canvas::scaled(448, 224, 1.), "toast");
}

#[test]
fn confirmation_stays_on_button_and_expires() {
    let mut a = app();
    a.terminal.offline = true;
    let mut c = Canvas::scaled(912, 608, 1.);
    for id in ["scan", "connected", "quick"] {
        a.terminal.pending = Some(Confirmation {
            action: id.into(),
            armed: Instant::now(),
            count: 13,
        });
        assert!(a.terminal.pending.as_ref().unwrap().matches(id));
        assert!(!a.terminal.pending.as_ref().unwrap().matches("check"));
        a.render(&mut c, Main);
        let x = if id == "connected" { 772 } else { 523 };
        assert_eq!(c.hit(x, 468), id);
        assert_eq!(c.hit(806, 402), "disarm");
        assert!(!c.hits.iter().any(|(_, id)| id == "diag"));
        a.act(null_mut(), id).unwrap();
        assert!(a.work.is_none() && a.terminal.message.is_some());
        a.act(null_mut(), "close").unwrap();
        assert!(a.terminal.pending.is_none());
        assert!(a.terminal.message.is_none());
        a.terminal.pending = Some(Confirmation {
            action: id.into(),
            armed: Instant::now() - ms(8001),
            count: 13,
        });
        assert!(!a.terminal.pending.as_ref().unwrap().matches(id));
        assert!(a.terminal.expire());
        assert!(!a.terminal.expire());
    }
}

#[test]
fn pending_cancel_or_navigation_never_launches() {
    for cancel in ["close", "disarm", "settings", "threads2"] {
        let mut a = app();
        a.terminal.offline = true;
        a.terminal.pending = Some(Confirmation {
            action: "scan".into(),
            armed: Instant::now(),
            count: 2,
        });
        a.act(null_mut(), cancel).unwrap();
        assert!(a.terminal.pending.is_none() && a.work.is_none() && a.visible);
    }
}
#[test]
fn no_system_actions_in_offline_preview() {
    let mut a = app();
    a.terminal.offline = true;
    for id in [
        "mode-auto", "mode-manual", "mode-off", "offer-apply", "offer-decline", "start-check",
        "svc-apply", "svc-game-all", "svc-hosts-undo", "svc-review-hosts", "svc-review-ip", "svc-previous",
        "zap-notify",
        "tg-notify",
        "update-tg",
        "auto",
        "tg_start",
        "auto_update",
        "pause30",
        "watch-toggle",
        "swap-mode",
        "resume",
        "check",
        "proxyrestart",
        "install",
        "clear_pool",
        "local",
        "pick2",
        "self",
        "paste",
        "exit",
        "cancel",
        "browse",
        "dir0",
        "latest",
        "restore-profile",
        "check-all",
    ] {
        a.act(null_mut(), id).unwrap();
        assert!(a.work.is_none() && a.terminal.message.is_some(), "{id}");
        a.terminal.message = None;
    }
}

#[test]
fn stopped_state_and_full_error_pagination() {
    let mut a = app();
    let long = format!(
        "ошибка восстановления\n{}\n{}",
        "x".repeat(392),
        "длинное сообщение с пробелами и кириллицей ".repeat(120)
    );
    for cols in [39, 82] {
        let lines = message_rows(&long, cols);
        assert!(lines.iter().all(|row| row.chars().count() <= cols));
        assert_eq!(lines.concat(), long.replace('\n', ""));
    }
    for page in [Main, Compact] {
        a.page = page;
        let (w, h) = page.size();
        let mut c = Canvas::scaled(w, h, 1.);
        a.terminal.stopped = true;
        a.terminal.unknown = false;
        a.terminal.show_error(long.clone());
        a.render(&mut c, page);
        assert!(c.hits.iter().any(|(_, id)| id == "restore-profile"));
        assert!(!c.hits.iter().any(|(_, id)| id == "scan"));
        let mut moves = 0;
        while c.hits.iter().any(|(_, id)| id == "error-next") {
            a.act(null_mut(), "error-next").unwrap();
            a.render(&mut c, page);
            moves += 1;
            assert!(moves < 50);
        }
        assert!(moves > 0);
        for _ in 0..moves {
            a.act(null_mut(), "error-prev").unwrap();
        }
        assert_eq!(a.terminal.message.as_ref().unwrap().1, 0);
        a.terminal.stopped = false;
        a.render(&mut c, page);
        assert!(!c.hits.iter().any(|(_, id)| id == "restore-profile"));
        a.act(null_mut(), "close").unwrap();
        assert!(a.terminal.message.is_none());
    }
}
#[test]
fn timer_stays_after_completion_in_both_sizes() {
    let mut a = app();
    a.look.motion = false;
    for page in [Main, Compact] {
        a.page = page;
        let (w, h) = page.size();
        let mut c = Canvas::scaled(w, h, 1.);
        a.timer = CheckTimer::Running(Instant::now() - ms(70000));
        a.timer.stop();
        a.apply("100\nALT13 · Подбор завершён\nALT13|3|375,354,425|355,374,378|74,94,334\n26.12 20:00:00");
        assert_eq!(a.timer.seconds(), Some(70));
        a.render(&mut c, page);
        let timer = c.pixels();
        a.timer = CheckTimer::Idle;
        a.render(&mut c, page);
        let (y0, y1) = if page == Main { (391, 420) } else { (224, 248) };
        let region = (y0 * w) as usize..(y1 * w) as usize;
        assert!(
            timer[region.clone()] != c.pixels()[region],
            "missing timer on {w}px window"
        );
        a.act(null_mut(), "settings").unwrap();
        a.timer = CheckTimer::Done(70);
        a.act(null_mut(), "close").unwrap();
        assert_eq!(a.timer.seconds(), Some(70));
    }
}

#[test]
fn monitor_preserves_completed_manual_timer_and_rollback_details() {
    let mut a = app();
    a.timer = CheckTimer::Done(70);
    a.data = Series::default();
    a.apply_watch_sample("100\nпроверено\nALT13|1|341|107|54\n27.12 09:55:30");
    assert_eq!(a.timer.seconds(), Some(70));
    a.watch_message("-1\nошибка восстановления · профиль изменён извне\n");
    assert_eq!(a.progress, -1);
    assert!(a.status.contains("профиль изменён извне"));
    assert_eq!(a.timer.seconds(), Some(70));
}

#[test]
fn clock_redraw_only_changes_its_rectangle_at_all_scales() {
    let a = app();
    for page in [Main, Settings, Updates, Folders, Setup, Support, Service, Selection, Monitor] {
        assert!(a.has_clock(page));
        for scale in [1., 1.25, 1.5, 2.] {
            let mut c = Canvas::scaled(912, 608, scale);
            a.render(&mut c, page);
            App::draw_clock(&mut c, "27.12 10:59:59");
            let before = c.pixels();
            App::draw_clock(&mut c, "27.12 11:00:00");
            let after = c.pixels();
            let stride = (912. * scale).round() as usize;
            let changed = before
                .iter()
                .zip(&after)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(i, _)| (i % stride, i / stride))
                .collect::<Vec<_>>();
            assert!(!changed.is_empty());
            for (x, y) in changed {
                assert!(
                    x >= (277. * scale).round() as usize && x < (381. * scale).round() as usize
                );
                assert!(y >= (16. * scale).round() as usize && y < (44. * scale).round() as usize);
            }
        }
    }
    for page in [Table, Details, Diag, Compact] {
        assert!(!a.has_clock(page))
    }
}
#[test]
fn transitions_settle_and_respect_motion() {
    let mut a = app();
    a.look.motion = true;
    a.terminal.changing = "threads4".into();
    a.terminal.effect = Some(Instant::now());
    assert_ne!(a.option_label(true, "×4", "threads4"), "[×4]");
    assert_eq!(a.option_label(true, "блюр", "bg-blur"), "[блюр]");
    let mut c = Canvas::scaled(912, 608, 1.);
    a.reveal = Instant::now();
    a.render(&mut c, Main);
    let at_start = c.pixels();
    a.reveal = Instant::now() - ms(620);
    a.render(&mut c, Main);
    let end = c.pixels();
    let bars = 912 * 320..912 * 363;
    assert!(at_start[bars.clone()] != end[bars.clone()]);
    a.reveal = Instant::now();
    a.look.motion = false;
    a.render(&mut c, Main);
    assert!(end[bars.clone()] == c.pixels()[bars]);
    assert_eq!(a.option_label(true, "×4", "threads4"), "[×4]");
}
#[test]
fn update_rate_limit_shows_http_code_and_request_chain() -> Result<()> {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0")?;
    let address = server.local_addr()?;
    let reply = thread::spawn(move || -> Result<()> {
        let (mut peer, _) = server.accept()?;
        peer.set_read_timeout(Some(ms(2500)))?;
        let mut data = [0u8; 2048];
        ensure!(peer.read(&mut data)? > 0);
        peer.write_all(
            b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        Ok(())
    });
    let r = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(ms(2500))
        .build()?
        .get(format!("http://{address}/release"))
        .send()?
        .error_for_status()
        .context("основной запрос");
    reply.join().unwrap()?;
    let mut t = Terminal::default();
    assert_eq!(t.save_failure(2, r.unwrap_err()), "github · http 429");
    let details = t.update_errors[2].as_ref().unwrap();
    for word in ["основной запрос", "429", "tgwsproxy", "/release"] {
        assert!(details.contains(word), "{details}");
    }
    Ok(())
}
#[test]
fn update_feedback_is_scoped_to_its_component() {
    let mut a = app();
    a.terminal.zap_check = Some(thread::spawn(|| bail!("нет манифеста")));
    a.terminal.tg_check = Some(thread::spawn(|| Ok(String::new())));
    let start = Instant::now();
    while a.terminal.tg_check.is_some() || a.terminal.zap_check.is_some() {
        assert!(start.elapsed() < ms(3000));
        thread::sleep(ms(5));
        a.terminal.poll();
    }
    assert!(a.terminal.update_errors[1]
        .as_deref()
        .unwrap()
        .contains("нет манифеста"));
    assert!(a.terminal.update_errors[2].is_none());
    assert_eq!(a.terminal.tg_status, "актуально");
    let mut c = Canvas::scaled(912, 608, 1.);
    a.render(&mut c, Updates);
    assert_eq!(c.hit(446, 213), "failure-1");
    a.act(null_mut(), "failure-1").unwrap();
    assert!(a
        .terminal
        .message
        .as_ref()
        .unwrap()
        .0
        .contains("нет манифеста"));
}
