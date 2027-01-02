// Compare identical fixture frames including GDI, premultiplication and the
// dirty-rectangle upload. The HWND stays hidden. No profile jobs or UI loop.
#[test]
#[ignore = "isolated renderer benchmark"]
fn renderer_cost() {
    let dir = env::temp_dir().join(format!("hz-render-{}", stamp()));
    fs::create_dir(&dir).unwrap();
    LAB_STATE.set(dir.clone()).unwrap();
    let mut a = app();
    a.timer = CheckTimer::Done(14);
    a.art = None;
    a.look.art = 1;
    a.look.opacity = 35;
    let window = unsafe { create("HappyZapret.FixtureCost", true) };
    assert!(!window.is_null());
    for scale in [1., 1.5, 2.] {
        for mode in [Background::Blur, Background::Black] {
            a.look.background = mode;
            let mut c = Canvas::scaled(912, 608, scale);
            let mut full = Vec::new();
            let mut art = Vec::new();
            for frame in 0..110 {
                a.art_time = frame as f64 / 12.;
                let start = Instant::now();
                a.render(&mut c, Main);
                c.show(window, a.alpha(), 255);
                let full_time = start.elapsed().as_micros();
                a.art_time += 1. / 12.;
                let start = Instant::now();
                let area = a.terminal_animation(&c, Main).unwrap();
                c.show_art(window, a.alpha(), area);
                let patch_time = start.elapsed().as_micros();
                if frame >= 10 {
                    full.push(full_time);
                    art.push(patch_time);
                }
            }
            full.sort_unstable();
            art.sort_unstable();
            println!(
                "scale={scale} mode={mode:?} full_us={} p95_us={} part_us={} part_p95_us={}",
                full[49], full[94], art[49], art[94]
            );
        }
    }
    unsafe {
        DestroyWindow(window);
    }
    fs::remove_dir_all(dir).unwrap();
}

fn renderer_usage() -> [usize; 4] {
    use windows_sys::Win32::System::ProcessStatus::*;
    unsafe {
        let p = GetCurrentProcess();
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        assert_ne!(
            K32GetProcessMemoryInfo(
                p,
                (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                size_of_val(&m) as u32
            ),
            0
        );
        [
            GetGuiResources(p, GR_GDIOBJECTS) as usize,
            GetGuiResources(p, GR_USEROBJECTS) as usize,
            m.PrivateUsage / 1024,
            m.WorkingSetSize / 1024,
        ]
    }
}

#[test]
#[ignore = "run alone to count process-wide GDI and USER handles"]
fn renderer_resources() {
    let mut a = app();
    let frame = |a: &mut App, page: Page, scale: f64| {
        a.page = page;
        let (w, h) = page.size();
        let mut c = Canvas::scaled(w, h, scale);
        a.render(&mut c, page);
        c
    };
    for (page, scale) in [(Main, 1.), (Settings, 1.5), (Compact, 1.), (Toast, 2.)] {
        drop(frame(&mut a, page, scale));
    }
    let start = renderer_usage();
    let mut peak = start;
    for n in 0..100 {
        for (page, scale) in [(Main, 1.), (Settings, 1.5), (Compact, 1.), (Toast, 2.)] {
            a.look.background = if n % 2 == 0 {
                Background::Blur
            } else {
                Background::Black
            };
            let c = frame(&mut a, page, scale);
            let live = renderer_usage();
            for (p, v) in peak.iter_mut().zip(live) {
                *p = (*p).max(v);
            }
            drop(c);
        }
    }
    let end = renderer_usage();
    println!(
        "400 frames [GDI, USER, private KiB, WS KiB] start={start:?}, peak={peak:?}, end={end:?}"
    );
    assert_eq!(start[..2], end[..2]);
}

// Invoke in a fresh test process per case with HZ_RENDER_MODE=blur or black,
// HZ_RENDER_SCALE=1, 1.5 or 2 and --exact --ignored --test-threads=1 --nocapture.
// The parent is sized but never shown. When blur is enabled, the Composition target is attached,
// but DWM may skip occluded GPU work. These are process costs, not GPU timings.
#[test]
#[ignore = "one renderer mode per process, requires Windows Composition"]
fn renderer_mode_profile() {
    // Higher resolution than GetProcessTimes on quiet frames. Report cycles
    // directly since processor frequency can change during the sample.
    fn process_cycles() -> u64 {
        #[link(name = "kernel32")]
        extern "system" {
            fn QueryProcessCycleTime(process: HANDLE, cycles: *mut u64) -> i32;
        }
        let mut cycles = 0;
        unsafe {
            assert_ne!(QueryProcessCycleTime(GetCurrentProcess(), &mut cycles), 0);
        }
        cycles
    }

    fn cpu_ticks() -> u64 {
        // Both totals cover all process threads, in 100 ns units. Short
        // samples can round down to zero with the Windows accounting clock.
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            assert_ne!(
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                ),
                0
            );
        }
        let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
        ticks(kernel) + ticks(user)
    }

    // Keep the Composition dispatcher responsive. All deadlines use the
    // phase origin so rendering time and scheduler delays do not accumulate.
    fn pump_until(deadline: Instant) {
        unsafe {
            let mut msg = MSG::default();
            loop {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return;
                }
                let wait = remaining.as_nanos().div_ceil(1_000_000) as u32;
                assert_ne!(
                    MsgWaitForMultipleObjectsEx(0, null(), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE),
                    WAIT_FAILED
                );
            }
        }
    }

    struct Fixture(P, HWND);
    impl Drop for Fixture {
        fn drop(&mut self) {
            unsafe {
                if !self.1.is_null() {
                    DestroyWindow(self.1);
                }
            }
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let kind = env::var("HZ_RENDER_MODE").expect("HZ_RENDER_MODE=blur or black");
    let mode = match kind.as_str() {
        "blur" => Background::Blur,
        "black" => Background::Black,
        _ => panic!("HZ_RENDER_MODE=blur or black"),
    };
    let scale: f64 = env::var("HZ_RENDER_SCALE")
        .unwrap_or_else(|_| "1".into())
        .parse()
        .unwrap();
    assert!((0.75..=2.).contains(&scale));
    let cores = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    assert!(cores > 0);
    let path = env::temp_dir().join(format!("hz-render-profile-{}", stamp()));
    fs::create_dir(&path).unwrap();
    let mut fixture = Fixture(path, null_mut());
    LAB_STATE.set(fixture.0.clone()).unwrap();
    let mut a = app();
    a.timer = CheckTimer::Done(14);
    a.art = None;
    a.auto = true;
    a.look.art = 1;
    a.look.opacity = 35;
    a.look.blur = 65;
    a.look.background = mode;
    a.search.enabled = false;
    let ui = UiComposition::new();
    let parent = unsafe { create("HappyZapret.HiddenRendererProfile", false) };
    assert!(!parent.is_null());
    fixture.1 = parent;
    let (w, h) = Main.size();
    let mut c = Canvas::scaled(w, h, scale);
    c.resize_at_current_position(parent);
    let mut surface = Surface::default();
    let child = surface.target(&ui, parent, a.blur_strength(), 255);
    let composited = mode == Background::Blur;
    assert!(surface.available());
    assert_eq!(child != parent, composited);
    assert_eq!(surface.has_backdrop(), composited);

    // Touch the same resources in both processes before the first sample.
    for i in 0..24 {
        a.art_time = i as f64 / 12.;
        a.render(&mut c, Main);
        c.show(child, a.alpha(), 255);
        pump_until(Instant::now());
    }
    unsafe {
        let mut r = RECT::default();
        assert_ne!(GetClientRect(child, &mut r), 0);
        assert_eq!(r.right, (w as f64 * scale).round() as i32);
        assert_eq!(r.bottom, (h as f64 * scale).round() as i32);
        assert_eq!(IsWindowVisible(parent), 0);
        assert_eq!(IsWindowVisible(child), 0);
    }
    pump_until(Instant::now() + ms(250));
    println!("\nrenderer mode={kind} scale={scale} cores={cores} blur={} opacity={} composition={} visible=0", a.blur_strength(), if composited { a.look.opacity } else { 100 }, u8::from(composited));
    for (phase, frames, rate) in [("clock", 3, 1), ("stars", 60, 12), ("full", 360, 0)] {
        a.look.animate_art = phase != "clock";
        a.art_time = 0.;
        a.render(&mut c, Main);
        c.show(child, a.alpha(), 255);
        let mut timings = Vec::with_capacity(frames);
        let cpu = cpu_ticks();
        let first_cycle = process_cycles();
        let start = Instant::now();
        for i in 1..=frames {
            if rate > 0 {
                pump_until(start + Duration::from_secs_f64(i as f64 / rate as f64));
            } else {
                pump_until(Instant::now());
            }
            let frame = Instant::now();
            let target = surface.target(&ui, parent, a.blur_strength(), 255);
            if rate == 0 {
                // Cycling the real controls exercises hover transitions.
                let x = ([169., 456., 743.][i % 3] * scale).round() as i32;
                c.hot = c.hit(x, (469. * scale).round() as i32);
                assert!(!c.hot.is_empty());
                a.art_time = i as f64 / 12.;
                a.render(&mut c, Main);
                c.show(target, a.alpha(), 255);
            } else {
                if i % rate == 0 {
                    App::draw_clock(&mut c, &format!("27.12 10:40:{:02}", i / rate));
                    c.show_art(target, a.alpha(), (277, 16, 104, 28));
                }
                if a.look.animate_art {
                    a.art_time = i as f64 / 12.;
                    let area = a.terminal_animation(&c, Main).unwrap();
                    c.show_art(target, a.alpha(), area);
                }
            }
            timings.push(frame.elapsed().as_micros());
        }
        let elapsed = start.elapsed().as_secs_f64();
        let cycles = process_cycles() - first_cycle;
        let cpu_s = (cpu_ticks() - cpu) as f64 / 10_000_000.;
        let core_pct = cpu_s * 100. / elapsed;
        let [gdi, user, private_kib, ws_kib] = renderer_usage();
        let mut handles = 0;
        unsafe {
            assert_ne!(GetProcessHandleCount(GetCurrentProcess(), &mut handles), 0);
        }
        timings.sort_unstable();
        let median = (timings[(frames - 1) / 2] + timings[frames / 2]) as f64 / 2.;
        let p95 = timings[(frames * 95).div_ceil(100) - 1];
        println!(
            "mode={kind} scale={scale} phase={phase} frames={frames} wall_s={elapsed:.4} cpu_ms={:.3} cpu_core_pct={core_pct:.4} cpu_machine_pct={:.4} cpu_cycles={cycles} private_kib={private_kib} ws_kib={ws_kib} handles={handles} gdi={gdi} user={user} median_us={median:.1} p95_us={p95}",
            cpu_s * 1000.,
            core_pct / f64::from(cores)
        );
    }
    assert!(surface.available());
    assert_eq!(surface.has_backdrop(), composited);
}
