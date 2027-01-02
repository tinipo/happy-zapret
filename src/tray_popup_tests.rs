use super::*;
use windows_sys::Win32::System::StationsAndDesktops::*;

// This test NEVER switches the user's input desktop or sends global input.
// Both windows and the native menu are created on a private, noninteractive
// desktop. Only the test's own HWND receives posted messages.
#[test]
#[ignore = "requires a Windows session that permits a private desktop"]
fn native_tray_dismissal() {
    struct Desktop(HDESK);
    impl Drop for Desktop {
        fn drop(&mut self) {
            // SAFETY: both GUI threads exit before the desktop is closed.
            unsafe {
                CloseDesktop(self.0);
            }
        }
    }
    // SAFETY: no other desktop is opened. A fresh thread owns the GUI queue.
    let desktop = Desktop(unsafe {
        CreateDesktopW(
            w(format!("HappyTrayTest-{}", std::process::id())).as_ptr(),
            null(),
            null(),
            0,
            DESKTOP_CREATEMENU | DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS,
            null(),
        )
    });
    assert!(!desktop.0.is_null(), "{}", std::io::Error::last_os_error());
    let desk = desktop.0 as isize;
    // SAFETY: all window operations occur on this desktop. The worker's
    // window is accessed only through its published session handle.
    thread::spawn(move || unsafe {
        assert_ne!(SetThreadDesktop(desk as HDESK), 0);
        let bg = UiWindow(CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
            null(),
            WS_POPUP | WS_VISIBLE,
            20,
            20,
            90,
            90,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        ));
        assert!(!bg.0.is_null());
        for case in [
            "escape",
            "cancel",
            "focus",
            "app-switch",
            "outside",
            "submenu",
            "select",
            "repeat",
            "layout",
            "layout-sub",
            "layout-monitor",
            "layout-pause",
            "layout-service",
        ] {
            let state = Arc::<Mutex<Session>>::default();
            let slot = state.clone();
            let items = if case.starts_with("layout") {
                tray_tests::app().tray_menu(tray_tests::running()).items
            } else {
                vec![
                    TrayItem::item(1, "open", true),
                    TrayItem::group("more", vec![TrayItem::item(2, "options", true)]),
                ]
            };
            let worker = thread::spawn(move || {
                assert_ne!(SetThreadDesktop(desk as HDESK), 0);
                // Inactive desktops do not have a foreground window. Exercise
                // the same native tracking loop with the thread's active window.
                track(&items, POINT { x: 150, y: 150 }, &slot, |h| {
                    if activate(h) {
                        return true;
                    }
                    assert!(GetForegroundWindow().is_null());
                    SetActiveWindow(h);
                    GetActiveWindow() == h
                })
                .unwrap()
            });
            let limit = Instant::now() + ms(2000);
            let owner = loop {
                let hwnd = state.lock().unwrap().owner as HWND;
                let mut info = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                if !hwnd.is_null()
                    && GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, null_mut()), &mut info) != 0
                    && info.hwndMenuOwner == hwnd
                {
                    break hwnd;
                }
                if worker.is_finished() || Instant::now() >= limit {
                    panic!(
                        "{case}: menu not active, owner={hwnd:?}, foreground={:?}, done={}",
                        GetForegroundWindow(),
                        worker.is_finished()
                    );
                }
                pump();
            };
            assert!(GetForegroundWindow().is_null() || GetForegroundWindow() == owner);
            let send = |msg, wp, lp| {
                assert_ne!(PostMessageW(owner, msg, wp, lp), 0);
            };
            let key = |vk: u16| {
                send(WM_KEYDOWN, vk as usize, 1);
            };
            match case {
                "escape" | "repeat" => key(VK_ESCAPE),
                "cancel" => send(WM_CANCELMODE, 0, 0),
                "focus" => send(WM_ACTIVATE, WA_INACTIVE as usize, bg.0 as isize),
                "app-switch" => send(WM_ACTIVATEAPP, 0, 0),
                "outside" => send(WM_LBUTTONDOWN, 1, -1),
                "layout" => {
                    for _ in 0..10 {
                        pump();
                    }
                    let root = FindWindowW(w("#32768").as_ptr(), null());
                    check_layout(root, "tray-root");
                    key(VK_ESCAPE);
                }
                "submenu" | "layout-sub" | "layout-monitor" | "layout-pause" | "layout-service" => {
                    // Windows includes disabled rows and skips separators.
                    let row = match case {
                        "layout-sub" => 4,
                        "layout-monitor" => 5,
                        "layout-pause" => 6,
                        "layout-service" => 8,
                        _ => 2,
                    };
                    for _ in 0..row {
                        key(VK_DOWN);
                    }
                    for _ in 0..5 {
                        pump();
                    }
                    key(VK_RIGHT);
                    let mut visible = 0;
                    for _ in 0..80 {
                        pump();
                        let mut popup = null_mut();
                        visible = 0;
                        loop {
                            popup = FindWindowExW(null_mut(), popup, w("#32768").as_ptr(), null());
                            if popup.is_null() {
                                break;
                            }
                            if IsWindowVisible(popup) != 0 {
                                visible += 1;
                            }
                        }
                        if visible == 2 {
                            break;
                        }
                    }
                    assert_eq!(visible, 2, "submenu missing");
                    if let Some(name) = case.strip_prefix("layout-") {
                        for _ in 0..10 {
                            pump();
                        }
                        check_layout(
                            FindWindowW(w("#32768").as_ptr(), null()),
                            &format!("tray-{name}"),
                        );
                    }
                    send(WM_LBUTTONDOWN, 1, -1);
                }
                "select" => {
                    key(VK_DOWN);
                    key(VK_RETURN);
                }
                _ => unreachable!(),
            }
            let until = Instant::now() + ms(900);
            while !worker.is_finished() && Instant::now() < until {
                pump();
            }
            if !worker.is_finished() {
                PostMessageW(owner, WM_CANCELMODE, 0, 0);
                panic!("{case}: popup did not close");
            }
            assert_eq!(
                worker.join().unwrap(),
                usize::from(case == "select"),
                "{case}"
            );
            assert_eq!(state.lock().unwrap().owner, 0);
            assert_eq!(IsWindow(owner), 0);
            println!("{case} OK");
        }
    })
    .join()
    .unwrap();
}

unsafe fn pump() {
    let mut m = MSG::default();
    while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    thread::sleep(ms(5));
}

unsafe fn check_layout(h: HWND, name: &str) {
    let mut r = RECT::default();
    assert!(!h.is_null() && GetWindowRect(h, &mut r) != 0);
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    println!("{name}: {width} x {height}");
    assert!(width > 80 && height > 70);
    // MN_GETHMENU queries our own system popup on the isolated desktop.
    let mut result = 0;
    assert_ne!(
        SendMessageTimeoutW(h, MN_GETHMENU, 0, 0, SMTO_ABORTIFHUNG, 500, &mut result),
        0
    );
    let menu = result as HMENU;
    assert!(!menu.is_null());
    let n = GetMenuItemCount(menu);
    assert!(n >= 2);
    let mut y = r.top;
    for i in 0..n {
        let mut row = RECT::default();
        assert_ne!(GetMenuItemRect(null_mut(), menu, i as u32, &mut row), 0);
        assert!(row.top >= y && row.bottom > row.top && row.bottom <= r.bottom);
        assert!(row.left >= r.left && row.right <= r.right);
        y = row.bottom;
    }
    #[cfg(feature = "terminal")]
    if std::env::var_os("HZ_SNAPSHOT_TRAY").is_some() {
        let c = Canvas::scaled(width, height, 1.0);
        c.save_native_menu(h, name);
    }
}
