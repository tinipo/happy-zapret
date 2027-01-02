// Render the same data through the native GDI backend. No Windows display mode changes.
#[test]
fn desktop_readability_matrix() {
    let save = env::var_os("HZ_SCREEN_TEST").is_some();
    let mut a = app();
    a.look.art = 1;
    a.look.animate_art = true;
    a.art_time = 1.25;
    a.look.motion = true;
    a.art = None;
    a.when = "27.12 10:40:22".into();
    a.alt = "EXP".into();
    a.profile.alt = "general (EXP)".into();
    a.status = "EXP · Подбор завершён".into();
    a.data = parse("EXP|3|450,395,362|401,351,359|154,112,92");
    a.timer = CheckTimer::Done(14);
    a.auto = true;
    a.search.enabled = false;
    a.look.background = Background::Black;
    a.look.compact = false;
    a.can_blur = true;
    let mut audit = String::new();
    if save {
        fs::create_dir_all("target/ui-review").unwrap();
    }
    for (screen, dpi) in [
        (1080, 96),
        (1440, 96),
        (1440, 120),
        (1440, 128),
        (2160, 96),
        (2160, 144),
        (2160, 192),
    ] {
        let scale = dpi as f64 / 96.;
        let screen_w = screen * 16 / 9;
        for (page, label) in [
            (Main, "main"),
            (Settings, "settings"),
            (Compact, "compact"),
            (Toast, "toast"),
            (Updates, "updates"),
            (Details, "details"),
            (Diag, "diagnostics"),
            (Folders, "folders"),
            (Table, "profiles"),
        ] {
            a.page = page;
            let (w, h) = page.size();
            let fit = Canvas::fit(w, h, dpi, screen_w, screen - (48. * scale).round() as i32);
            assert_eq!(fit, scale);
            let mut c = Canvas::scaled(w, h, fit);
            a.render(&mut c, page);
            if a.has_clock(page) {
                App::draw_clock(&mut c, "27.12 10:40:22");
            }
            let width = (w as f64 * scale).round() as i32;
            let height = (h as f64 * scale).round() as i32;
            assert_eq!(c.pixels().len(), (width * height) as usize);
            for (r, id) in &c.hits {
                if id.is_empty() || id == "open" || id.starts_with("metric-open") {
                    continue;
                }
                assert!(
                    r.left >= 0 && r.top >= 0 && r.right <= width && r.bottom <= height,
                    "{label} {id} {scale}"
                );
                assert_eq!(
                    c.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2),
                    *id,
                    "{label} {scale}"
                );
            }
            if matches!(page, Main | Settings | Toast | Compact | Updates) {
                assert!(
                    c.clipped.is_empty(),
                    "{label} at {dpi} dpi: {:?}",
                    c.clipped
                );
            }
            if save {
                audit.push_str(&format!(
                    "{screen} {dpi} {label} {width}x{height} clipped={:?}\n",
                    c.clipped
                ));
                c.terminal_capture(&format!("ui-review/screen-{screen}-{dpi}-{label}"));
            }
        }
    }
    if save {
        fs::write("target/ui-review/display-test.txt", audit).unwrap();
    }
}
