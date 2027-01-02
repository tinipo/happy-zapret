#[cfg(test)]
mod terminal_tests {
    use super::*;
    include!("terminal_regressions.rs");
    include!("menu_motion_tests.rs");
    include!("toast_tests.rs");
    include!("display_tests.rs");
    include!("renderer_cost.rs");
    include!("screen_previews.rs");
    include!("controls_tests.rs");
    include!("update_center_tests.rs");
    #[test]
    #[ignore = "interactive, read-only UI benchmark"]
    fn native_ui_benchmark() {
        if std::env::var_os("HZ_UI_TEST_RENDERER").is_some() {
            let dir = env::temp_dir().join(format!("hz-ui-{}", stamp()));
            fs::create_dir(&dir).unwrap();
            LAB_STATE.set(dir.clone()).unwrap();
            let result = super::run("");
            fs::remove_dir_all(dir).unwrap();
            result.unwrap()
        }
    }
    #[test]
    fn stale_lists_and_bad_rows_never_launch_jobs() {
        let mut a=app();
        for id in ["pick42","row17","dir400","row999999999999999999999","dir-4"] {
            assert!(a.act(null_mut(),id).is_err(),"{id}");
            assert!(a.work.is_none() && a.selected.is_none());
        }
    }
    fn app() -> App {
        let mut a = App::new(false);
        a.start_terminal();
        a.page = Main;
        a.terminal.unknown = false;
        a.terminal.stopped = false;
        a.look = Look::default();
        a.look.art = 0;
        a.look.motion = true;
        a.art = Some(Art::load());
        a.terminal.color = WHITE;
        a.alt = "ALT13".to_owned();
        a.profile.alt = "general (ALT13)".to_owned();
        a.reveal = Instant::now() - ms(1000);
        a.search.width = 2;
        a.data = parse("ALT13|3|375,354,425|355,374,378|74,94,334");
        a.when = "26.12 21:24:34".to_owned();
        a.progress = 100;
        a.fresh_measurement = true;
        a
    }
    #[test]
    fn terminal_actions_at_four_scales() {
        let mut a = app();
        for scale in [1., 1.25, 1.5, 2.] {
            for page in [
                Main, Compact, Settings, Updates, Toast, Details, Diag, Table, Folders, Setup, Service, Monitor, Selection,
            ] {
                a.page = page;
                let (w, h) = page.size();
                let mut c = Canvas::scaled(w, h, scale);
                a.render(&mut c, page);
                for (r, id) in &c.hits {
                    if id.is_empty()
                        || matches!(id.as_str(), "open")
                        || id.starts_with("metric-open")
                    {
                        continue;
                    }
                    let x = (r.left + r.right) / 2;
                    let y = (r.top + r.bottom) / 2;
                    assert!(
                        r.right <= (w as f64 * scale).round() as i32
                            && r.bottom <= (h as f64 * scale).round() as i32
                    );
                    assert_eq!(c.hit(x, y), *id, "scale {scale} at {x},{y}");
                }
                if matches!(page, Selection | Settings) {
                    for n in [1, 2, 4] {
                        let id = format!("threads{n}");
                        assert_eq!(width_value(&id), Some(n));
                        assert_eq!(c.hits.iter().filter(|(_, name)| name == &id).count(), 1);
                        assert_eq!(thread_label(2, n).contains('['), n == 2);
                    }
                }
            }
        }
        assert_eq!(thread_label(2, 2), "[×2]");
        assert_eq!(width_value("threads8"), None);
    }
    #[test]
    fn terminal_hover_no_background_or_underline() {
        let a = app();
        let mut c = Canvas::scaled(912, 608, 1.);
        a.render(&mut c, Main);
        let before = c.pixels();
        c.hot = "settings".into();
        a.render(&mut c, Main);
        let after = c.pixels();
        let area = |pixels: &Vec<u8>| {
            (10..48)
                .flat_map(|y| pixels[y * 912 + 701..y * 912 + 797].to_vec())
                .collect::<Vec<_>>()
        };
        let p = area(&before);
        let q = area(&after);
        assert!(q.iter().any(|&v| v > 100));
        assert!(p.iter().copied().max() > q.iter().copied().max());
        assert_eq!(q[0], 0);
        a.render(&mut c, Selection);
        let selection=c.pixels();
        for y in 481..487 {
            assert!(selection[y * 912 + 267..y * 912 + 399].iter().all(|&p| p == 0))
        }
        assert_eq!(c.hover(), 195);
        c.accent = PALETTE[2];
        assert_eq!(c.hover(), PALETTE[2]);
    }
    #[test]
    fn terminal_animation_and_bounds() {
        let mut a = app();
        let mut c = Canvas::scaled(912, 608, 1.);
        for kind in [0, 1, 2] {
            a.look.art = kind;
            a.art = match kind {
                0 => Some(Art::load()),
                2 => Some(Art::mask()),
                _ => None,
            };
            let mut hashes = std::collections::BTreeSet::new();
            for f in 0..a.frame_count() {
                a.frame = f;
                a.art_time = (f as f64 + 0.5) / 12.;
                c.start();
                a.paint_slot(&c, Main);
                let buf = c.pixels();
                let (x, y, w, h) = a.slot(Main);
                let mut hash = 0u64;
                for (i, p) in buf.iter().copied().enumerate().filter(|(_, p)| *p != 0) {
                    assert!(
                        (x..x + w).contains(&(i as i32 % 912))
                            && (y..y + h).contains(&(i as i32 / 912))
                    );
                    hash = hash.wrapping_mul(31).wrapping_add(i as u64 + p as u64);
                }
                assert_ne!(hash, 0);
                assert!(hashes.insert(hash), "duplicate frame {f}");
            }
            assert_eq!(hashes.len(), a.frame_count());
        }
    }
    #[test]
    fn terminal_partial_refresh_matches_full() {
        let mut a = app();
        for scale in [1., 1.25, 1.5, 2.] {
            for page in [Main, Settings, Compact, Setup] {
                let (w, h) = page.size();
                let mut c = Canvas::scaled(w, h, scale);
                // Match the event loop: animation-only refreshes begin after the
                // bar reveal has finished. Hold the independent clock constant.
                a.frame = 3;
                a.render(&mut c, page);
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                a.frame = 4;
                a.terminal_animation(&c, page).unwrap();
                let partial = c.pixels();
                a.render(&mut c, page);
                if a.has_clock(page) {
                    App::draw_clock(&mut c, "27.12 10:40:22");
                }
                let stride = (w as f64 * scale).round() as usize;
                if let Some(i) = partial.iter().zip(c.pixels()).position(|(a, b)| *a != b) {
                    panic!(
                        "partial draw at scale {scale}, pixel {},{}",
                        i % stride,
                        i / stride
                    )
                }
            }
        }
    }
    #[test]
    fn terminal_previews() {
        let mut a = app();
        let dir = std::path::Path::new("target");
        std::fs::create_dir_all(dir).unwrap();
        let mut c = Canvas::scaled(912, 608, 1.);
        for (page, name) in [
            (Main, "terminal-home"),
            (Settings, "terminal-options"),
            (Updates, "terminal-updates"),
            (Compact, "terminal-mini"),
            (Toast, "terminal-toast"),
        ] {
            let (w, h) = page.size();
            let mut view = Canvas::scaled(w, h, 1.);
            a.page = page;
            if page == Updates {
                a.status = "проверить наличие новой версии".into()
            }
            if page == Toast {
                a.status = "ALT13 · Подбор завершён".into()
            }
            a.render(&mut view, page);
            view.terminal_capture(name);
        }
        a.page = Main;
        a.terminal.zoom = true;
        a.frame = 2;
        a.render(&mut c, Main);
        c.terminal_capture("terminal-zoom");
        a.terminal.zoom = false;
        a.look.art = 1;
        a.art = None;
        a.terminal.color = PALETTE[1];
        a.alt = "FAKE TLS AUTO ALT2".into();
        a.render(&mut c, Main);
        c.terminal_capture("terminal-stars");
        let mut real = App::new(false);
        real.start_terminal();
        real.render(&mut c, Main);
        c.terminal_capture("terminal-actual");
        if std::env::var_os("HZ_PREVIEW_FRAMES").is_some() {
            std::fs::create_dir_all("target/terminal-frames").unwrap();
            real.look.art = 0;
            real.art = Some(Art::load());
            real.look.motion = true;
            real.render(&mut c, Main);
            for f in 0..8 {
                real.frame = f;
                real.terminal_animation(&c, Main).unwrap();
                c.terminal_capture(&format!("terminal-frames/always-{f}"));
            }
        }
    }
}
