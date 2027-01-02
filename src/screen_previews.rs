#[test]
fn background_migration_preserves_preferences_and_only_reads_legacy_files() -> Result<()> {
    let dir = env::temp_dir().join(format!("hz-background-{}", stamp()));
    fs::create_dir(&dir)?;
    let legacy = dir.join(LEGACY_BACKGROUND);
    let look = dir.join(LOOK_FILE);
    fs::write(&look, "35 65 1 1 0 v2 play")?;
    use Background::{Black, Blur};
    for (old, system, expected) in [
        ("1", Blur, Blur),
        ("1", Black, Black),
        ("2", Blur, Black),
        ("0", Black, Blur),
        ("bad", Black, Black),
        ("", Blur, Blur),
    ] {
        fs::write(&legacy, old)?;
        let saved = Look::load(&dir, system);
        assert_eq!(saved.background, expected);
        assert_eq!((saved.opacity, saved.blur, saved.art), (35, 65, 1));
        assert!(saved.compact && !saved.motion && saved.animate_art);
        assert_eq!(read(&legacy), old);
    }
    for kind in [Black, Blur] {
        let saved = Look {
            background: kind,
            blur: 0,
            ..Look::default()
        };
        atomic(look.clone(), saved.encode())?;
        fs::write(&legacy, if kind == Blur { "2" } else { "0" })?;
        let actual = Look::load(&dir, Black);
        assert_eq!(actual.background, kind);
        assert_eq!(actual.blur, 0);
        assert_eq!(actual.encode(), saved.encode());
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn background_settings_only_offer_two_modes_and_do_not_lose_slider_values() {
    let mut a = app();
    a.page = Settings;
    a.look.opacity = 35;
    a.look.blur = 65;
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        for kind in [Background::Black, Background::Blur] {
            a.look.background = kind;
            a.can_blur = true;
            a.render(&mut c, Settings);
            let actions: Vec<_> = c
                .hits
                .iter()
                .map(|(_, id)| id.as_str())
                .filter(|s| s.starts_with("bg"))
                .collect();
            assert_eq!(actions, ["bg-blur", "bg-black"]);
            for action in [
                "trans", "strength", "blur+", "blur-", "opacity+", "opacity-",
            ] {
                assert_eq!(
                    c.hits.iter().any(|(_, id)| id == action),
                    kind == Background::Blur
                );
            }
            assert_eq!(
                a.blur_strength(),
                if kind == Background::Blur { 65 } else { 0 }
            );
            assert_eq!(a.alpha(), if kind == Background::Blur { 89 } else { 255 });
            a.can_blur = false;
            a.render(&mut c, Settings);
            assert_eq!(a.alpha(), 255);
            assert!(c.clipped.is_empty());
            assert_eq!((a.look.blur, a.look.opacity), (65, 35));
        }
    }
    a.look.blur = 0;
    assert_eq!(a.alpha(), 89);
    a.look.opacity = 100;
    a.look.blur = 65;
    assert_eq!(a.blur_strength(), 0);
}

#[test]
fn screen_pages_and_hints_at_scale() {
    let save = env::var_os("HZ_SCREEN_TEST").is_some();
    let mut a = app();
    a.look.background = Background::Blur;
    a.look.opacity = 65;
    a.look.blur = 65;
    a.look.art = 1;
    a.art = None;
    a.art_time = 1.25;
    a.pool = Pool::example();
    a.version = "2.0.0".into();
    a.tg_version = "v1.12.0".into();
    // Published previews must never show the local proxy state or install path.
    a.tg_status = "Порт 1443 открыт".into();
    a.setup_version = None;
    a.dirs.clear();
    if save {
        fs::create_dir_all("target").unwrap();
    }
    a.when = "27.12 10:40:22".into();
    a.timer = CheckTimer::Done(14);
    a.auto = true;
    a.tg_start = true;
    a.auto_update = false;
    a.terminal.color = WHITE;
    a.search.enabled = false;
    a.terminal.controls = Controls::default();
    a.terminal.controls.managed = true;
    a.terminal.controls.service.ip = "по списку · 33336".into();
    a.terminal.controls.service.game = "disabled".into();
    a.terminal.controls.service.ws = "ws-disorder".into();
    a.terminal.controls.service.state = "0".repeat(64);
    a.search.auto = false;
    a.alt = "ALT12".into();
    a.profile.alt = "general (ALT12)".into();
    a.data = parse("ALT12|5|100,240,128,175,195|128,98,214,106,144|98,60,112,96,60|180|138|165");
    a.status = format!("{} · {}", a.alt, grade(&a.data));
    a.history_stamp = "последнее сравнение  /  27.12 10:40:22".into();
    a.rows = vec![
        (a.alt.clone(), a.data.clone()),
        (
            "ALT5".into(),
            parse("ALT5|5|245,230,218,276,345|108,125,158,115,153|89,102,118,92,111|230|115|176"),
        ),
        (
            "EXP".into(),
            parse("EXP|5|360,313,327,326,337|236,155,213,185,173|111,101,132,110,97|206|127|180"),
        ),
        ("SIMPLE FAKE ALT".into(), Series::default()),
        ("ALT8".into(), parse("ALT8|2|-1,-1|-1,-1|98,97")),
        (
            "FAKE TLS AUTO ALT".into(),
            parse("FAKE TLS AUTO ALT|2|-1,-1|-1,-1|132,97"),
        ),
    ];
    a.selected = None;
    a.offset = 0;
    a.not_started.clear();
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        for (page, name) in [
            (Main, "main"),
            (Main, "daylight"),
            (Main, "black"),
            (Main, "busy"),
            (Updates, "updates"),
            (Updates, "checked"),
            (Service, "service"),
            (Service, "filters"),
            (Selection, "selection"),
            (Table, "queue"),
            (Monitor, "monitor"),
            (Main, "offer"),
            (Support, "support"),
            (Setup, "setup"),
            (Settings, "settings"),
            (Compact, "compact"),
            (Toast, "toast"),
        ] {
            a.page = page;
            let checked = name == "checked";
            a.auto_update = checked;
            a.terminal.controls.notify_zap = checked;
            a.terminal.controls.notify_tg = checked;
            a.terminal.app_status = if checked {
                "актуально".into()
            } else {
                String::new()
            };
            a.terminal.zap_status = if checked {
                "доступна 2.0.1".into()
            } else {
                String::new()
            };
            a.terminal.tg_status = if checked {
                "актуально".into()
            } else {
                String::new()
            };
            a.terminal.upgrade_zap = checked;
            a.job = if name == "busy" {
                "watch".into()
            } else {
                String::new()
            };
            a.look.background = if name == "black" {
                Background::Black
            } else {
                Background::Blur
            };
            a.progress = if page == Setup { 0 } else { 100 };
            a.setup_proxy = false;
            a.tg = true;
            a.choice.clear();
            a.terminal.controls.back_report = Some(Main);
            a.terminal.controls.filters = name == "filters";
            a.search.enabled = matches!(name, "offer" | "monitor" | "busy");
            a.terminal.controls.offer =
                matches!(name, "offer" | "monitor").then(|| search::OfferTicket::preview("ALT11"));
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            a.render(&mut c, page);
            assert!(c.clipped.is_empty(), "{name} {scale} {:?}", c.clipped);
            if save && scale == 1. {
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                c.preview(&format!("ui-{name}"), a.alpha());
            }
            if page == Settings {
                for opacity in [5, 100] {
                    a.look.opacity = opacity;
                    a.render(&mut c, page);
                    assert!(c.clipped.is_empty(), "{opacity} {scale} {:?}", c.clipped);
                }
                a.look.opacity = 65;
            }
            if page == Main {
                for id in [
                    "selection",
                    "monitor",
                    "close",
                    "service",
                    "check",
                    "offer-apply",
                    "offer-decline",
                    "enlarge",
                ] {
                    c.hot = id.into();
                    a.render(&mut c, page);
                    assert!(c.clipped.is_empty(), "{id} {scale} {:?}", c.clipped);
                }
            }
        }
    }
}

#[test]
fn screen_ink_and_stars_match_after_partial_repaint() {
    let mut a = app();
    a.look.background = Background::Blur;
    a.look.animate_art = true;
    for scale in [1., 1.25, 4. / 3., 1.5, 2.] {
        for page in [Main, Compact, Settings, Toast] {
            a.page = page;
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            c.hot = "enlarge".into();
            for art in [0, 1] {
                a.look.art = art;
                a.art_time = 0.;
                a.frame = 0;
                a.render(&mut c, page);
                a.art_time = 0.75;
                a.frame = 3;
                a.terminal_animation(&c, page).unwrap();
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                let patched = c.frame_pixels(a.alpha());
                a.render(&mut c, page);
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                let full = c.frame_pixels(a.alpha());
                let diff = patched.iter().zip(full).position(|(a, b)| *a != b);
                assert!(
                    diff.is_none(),
                    "page={} art={art} scale={scale} pixel={diff:?}",
                    page as u32
                );
            }
        }
    }
}
