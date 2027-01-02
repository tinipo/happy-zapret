#[test]
fn menu_motion_tracks_navigation_and_rapid_changes() {
    let mut a = app();
    a.terminal.offline = true;
    a.look.animate_art = false;
    let click = |a: &mut App, id: &str| {
        let before = a.view_key();
        let choice = a.choice(id);
        assert!(!a.act(null_mut(), id).unwrap());
        a.feedback(before, choice, id);
    };
    click(&mut a, "service");
    let first = a.terminal.flight.unwrap();
    assert!(first.flow == Flow::Forward);
    assert_eq!(first.line.1, 60);
    assert!(first.frame(ms(0)).is_some());
    assert!(first.frame(ms(359)).is_some());
    assert!(first.frame(ms(360)).is_none());
    click(&mut a, "filters");
    assert_eq!(a.terminal.flight.unwrap().line.1, 135);
    let same = a.terminal.flight.unwrap().start;
    click(&mut a, "filters");
    assert_eq!(a.terminal.flight.unwrap().start, same);
    click(&mut a, "lists");
    assert!(a.terminal.flight.unwrap().flow == Flow::Back);
    click(&mut a, "close");
    assert!(a.page == Main && a.terminal.flight.unwrap().flow == Flow::Back);
    click(&mut a, "enlarge");
    assert!(a.terminal.flight.unwrap().flow == Flow::Open);
    click(&mut a, "art-back");
    assert!(a.terminal.flight.unwrap().flow == Flow::Fold);
    click(&mut a, "settings");
    click(&mut a, "threads4");
    assert_eq!(a.terminal.changing, "threads4");
    assert!(a.terminal.effect.is_some());
    let start = a.terminal.effect;
    click(&mut a, "threads4");
    assert_eq!(start, a.terminal.effect);
    click(&mut a, "threads1");
    assert_eq!(a.terminal.changing, "threads1");
    click(&mut a, "monitor");
    assert!(a.terminal.effect.is_none());
    a.terminal.flight.as_mut().unwrap().start = Instant::now() - ms(500);
    assert!(a.motion_frame().is_none() && a.terminal.flight.is_none());
    a.look.motion = false;
    click(&mut a, "close");
    click(&mut a, "threads2");
    assert!(a.terminal.flight.is_none() && a.terminal.effect.is_none());
    a.look.motion = true;
    click(&mut a, "close");
    a.terminal.show_error("тест".into());
    assert!(a.motion_frame().is_none() && a.terminal.flight.is_none());
}

#[test]
fn menu_motion_is_reversible_and_never_owns_input() {
    let mut a = app();
    a.look.art = 1;
    a.look.animate_art = false;
    a.terminal.color = PALETTE[3];
    for scale in [0.75, 1., 1.25, 4. / 3., 1.5, 2.] {
        for (page, from, zoom, id) in [
            (Main, Settings, false, "close"),
            (Settings, Main, false, "settings"),
            (Service, Service, false, "filters"),
            (Table, Diag, false, "history"),
            (Compact, Main, false, "small"),
            (Main, Main, true, "enlarge"),
            (Monitor, Monitor, false, "mode-auto"),
        ] {
            a.page = page;
            a.terminal.zoom = zoom;
            a.terminal.controls.filters = page == Service;
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            a.render(&mut c, page);
            let hits = |c: &Canvas| {
                c.hits
                    .iter()
                    .map(|(r, s)| (s.clone(), r.left, r.top, r.right, r.bottom))
                    .collect::<Vec<_>>()
            };
            let before = hits(&c);
            let base = c.frame_pixels(a.alpha());
            let old = ViewKey {
                page: from,
                zoom: false,
                filters: false,
            };
            let flight = Flight::new(old, a.view_key(), id);
            let mid = flight.frame(ms(160)).unwrap();
            let (_, y, _, _) = mid.draw(&c, false);
            let changed = c.frame_pixels(a.alpha());
            let width = (w as f64 * scale).round() as usize;
            let at = |v: i32| (v as f64 * scale).round() as usize * width;
            assert!(base[at(y)..at(y + 9)] != changed[at(y)..at(y + 9)]);
            assert!(base[..at(y)] == changed[..at(y)]);
            assert!(
                base[at(y + 9)..] == changed[at(y + 9)..],
                "action {id}, scale {scale}, y {y}"
            );
            if let Some(prompt) = mid.prompt() {
                FlightFrame::draw_prompt(&mut c, Some(prompt));
                FlightFrame::draw_prompt(&mut c, None);
            }
            for t in (0..360).step_by(20) {
                flight.frame(ms(t)).unwrap().draw(&c, false);
            }
            mid.draw(&c, true);
            let result = c.frame_pixels(a.alpha());
            let diff = result.iter().zip(&base).position(|(a, b)| a != b);
            assert!(diff.is_none(), "scale {scale} action {id} pixel {diff:?}");
            assert_eq!(hits(&c), before);
        }
    }
}

#[test]
#[ignore = "write offline PNG sequence and time a hidden layered window"]
fn menu_motion_demo() {
    let mut a = app();
    a.look.art = 1;
    a.look.animate_art = false;
    a.look.background = Background::Blur;
    a.look.opacity = 65;
    a.look.blur = 65;
    a.art = None;
    a.terminal.controls.managed = true;
    a.terminal.color = PALETTE[1];
    a.terminal.controls.service.ip = "по списку · 33336".into();
    a.terminal.controls.service.state = "пример".into();
    a.terminal.controls.service.game = "disabled".into();
    a.terminal.controls.service.ws = "ws-disorder".into();
    a.terminal.controls.notify_zap = false;
    a.terminal.controls.notify_tg = false;
    a.auto_update = false;
    a.tg_version = "v1.12.0".into();
    a.version = "2.0.0".into();
    a.search.enabled = false;
    a.tg_start = true;
    a.auto = true;
    a.alt = "ALT12".into();
    a.profile.alt = "general (ALT12)".into();
    a.when = "27.12 10:40:22".into();
    a.timer = CheckTimer::Done(14);
    a.data = parse("ALT12|5|100,240,128,175,195|128,98,214,106,144|98,60,112,96,60|180|138|165");
    fs::create_dir_all("target/demo").unwrap();
    let mut c = Canvas::scaled(912, 608, 1.);
    let mut count = 0;
    let mut shot = |a: &mut App, flight: Option<FlightFrame>, pulse: Option<u64>, delay: u32| {
        a.terminal.effect = pulse.map(|t| Instant::now() - ms(t));
        a.render(&mut c, a.page);
        if a.has_clock(a.page) {
            App::draw_clock(&mut c, "27.12 10:40:22");
        }
        if let Some(frame) = flight {
            frame.draw(&c, false);
            if let Some(prompt) = frame.prompt() {
                FlightFrame::draw_prompt(&mut c, Some(prompt));
            }
        }
        c.preview(&format!("demo/{count:03}-{delay:02}"), a.alpha());
        count += 1;
    };
    shot(&mut a, None, None, 65);
    for id in [
        "settings",
        "auto",
        "threads4",
        "close",
        "service",
        "filters",
        "lists",
        "close",
        "updates",
        "zap-notify",
        "close",
    ] {
        let before = a.view_key();
        let value = a.choice(id);
        match id {
            "settings" => a.page = Settings,
            "auto" => a.auto = false,
            "threads4" => a.search.width = 4,
            "service" => a.page = Service,
            "filters" | "lists" => a.terminal.controls.filters = id == "filters",
            "updates" => a.page = Updates,
            "zap-notify" => a.terminal.controls.notify_zap = true,
            "close" => a.page = Main,
            _ => unreachable!(),
        }
        a.feedback(before, value, id);
        if let Some(flight) = a.terminal.flight.take() {
            for t in (0..360).step_by(30) {
                shot(&mut a, flight.frame(ms(t)), None, 3);
            }
        } else {
            for t in (0..240).step_by(40) {
                shot(&mut a, None, Some(t), 4);
            }
        }
        shot(&mut a, None, None, if id == "close" { 23 } else { 49 });
    }
    let start = renderer_usage();
    let h = unsafe { create("HappyZapret.MotionFixture", true) };
    assert!(!h.is_null());
    for scale in [1., 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        a.page = Settings;
        a.render(&mut c, Settings);
        c.show(h, a.alpha(), 255);
        let flight = Flight::new(
            ViewKey {
                page: Main,
                ..a.view_key()
            },
            a.view_key(),
            "settings",
        );
        let mut times = Vec::new();
        for n in 0..340 {
            let frame = flight.frame(ms(n % 19 * 20));
            let previous = flight.frame(ms((n + 18) % 19 * 20));
            let now = Instant::now();
            let prompt = frame.and_then(FlightFrame::prompt);
            if prompt != previous.and_then(FlightFrame::prompt) {
                let area = FlightFrame::draw_prompt(&mut c, prompt);
                c.show_art(h, a.alpha(), area);
            }
            let area = frame.or(previous).unwrap().draw(&c, frame.is_none());
            c.show_art(h, a.alpha(), area);
            if n >= 40 {
                times.push(now.elapsed().as_micros());
            }
        }
        times.sort_unstable();
        println!(
            "scale={scale} frame_us median={} p95={}",
            times[149], times[284]
        );
    }
    unsafe {
        DestroyWindow(h);
    }
    println!(
        "GDI USER PrivateKiB WorkingSetKiB {start:?} -> {:?}",
        renderer_usage()
    );
}
