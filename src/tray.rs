#![no_std]
#![no_main]
#![windows_subsystem = "windows"]
// No polling while monitoring is disabled.
type H = isize;
type Ptr = *const u16;
#[repr(C)]
struct Class {
    style: u32,
    proc: unsafe extern "system" fn(H, u32, usize, H) -> H,
    extra: i32,
    window_extra: i32,
    instance: H,
    icon: H,
    cursor: H,
    background: H,
    menu: Ptr,
    name: Ptr,
}
#[repr(C)]
struct Icon {
    size: u32,
    hwnd: H,
    id: u32,
    flags: u32,
    callback: u32,
    image: H,
    tip: [u16; 128],
    state: u32,
    mask: u32,
    info: [u16; 256],
    version: u32,
    title: [u16; 64],
    info_flags: u32,
    guid: [u32; 4],
    balloon: H,
}
const _: () = assert!(core::mem::size_of::<Icon>() == 976);
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleW(name: Ptr) -> H;
    fn GetModuleFileNameW(h: H, p: *mut u16, n: u32) -> u32;
    fn ExitProcess(code: u32) -> !;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetForegroundWindow(h: H) -> i32;
    fn SetWindowPos(h: H, after: H, x: i32, y: i32, w: i32, height: i32, flags: u32) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
    fn RegisterWindowMessageW(name: Ptr) -> u32;
    fn CreateWindowExW(
        ex: u32,
        c: Ptr,
        name: Ptr,
        s: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        m: H,
        i: H,
        p: H,
    ) -> H;
    fn DefWindowProcW(h: H, msg: u32, w: usize, l: H) -> H;
    fn DispatchMessageW(m: *const u64) -> H;
    fn GetMessageW(m: *mut u64, h: H, min: u32, max: u32) -> i32;
    fn SetTimer(h: H, id: usize, ms: u32, callback: H) -> usize;
    fn RegisterHotKey(h: H, id: i32, modifiers: u32, key: u32) -> i32;
    fn UnregisterHotKey(h: H, id: i32) -> i32;
    fn KillTimer(h: H, id: usize) -> i32;
}
#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn Shell_NotifyIconW(action: u32, data: *const Icon) -> i32;
    fn ExtractIconW(i: H, path: Ptr, index: u32) -> H;
    fn ShellExecuteW(h: H, op: Ptr, file: Ptr, arg: Ptr, dir: Ptr, show: i32) -> H;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: ExitProcess is valid on this thread, including during a panic.
    unsafe { ExitProcess(3) }
}
// SAFETY: Icon contains only integers and integer arrays. All fields accept
// zero as an initial value and are populated before registration.
static mut DATA: Icon = unsafe { core::mem::zeroed() };
static mut EXE: [u16; 512] = [0; 512];
static mut WATCH: usize = 0;
static mut PAUSED: usize = 0;
static mut RESTART: u32 = 0;
fn wide<const N: usize>(s: &str) -> [u16; N] {
    let mut out = [0; N];
    for (p, c) in out.iter_mut().zip(s.encode_utf16()) {
        *p = c
    }
    out
}
// SAFETY: called only on the tray thread, which owns DATA and the icon.
unsafe fn quit() -> ! {
    Shell_NotifyIconW(2, &raw const DATA);
    ExitProcess(0)
}
// SAFETY: Windows dispatches this callback on the window's owning thread.
// The static buffers are initialized before the timer and icon are registered.
unsafe extern "system" fn proc(h: H, msg: u32, w: usize, l: H) -> H {
    if msg == 16 {
        quit()
    }
    if msg != 0 && msg == RESTART {
        Shell_NotifyIconW(0, &raw const DATA);
        return 0;
    }
    if msg == 0x8003 {
        return PAUSED as H;
    }
    if msg == 0x8005 {
        return WATCH.saturating_add(1) as H;
    }
    if msg == 0x8002 && matches!(w, 0 | 5 | 15 | 30 | 99) {
        KillTimer(h, 42);
        PAUSED = w;
        let delay = match w {
            5 => 300_000,
            15 => 900_000,
            30 => 1_800_000,
            _ => 0,
        };
        if delay != 0 && SetTimer(h, 42, delay, 0) == 0 {
            PAUSED = 99;
            return 0;
        }
        return 1;
    }
    if msg == 0x8004 && w <= 2 {
        if WATCH == w {
            return 1;
        }
        // State 3 preserves a manual preference while another application
        // owns the shortcut. Retry on the existing monitor timer, never swap.
        let next = if w == 1 && RegisterHotKey(h, 44, 0x4003, 0x4c) == 0 {
            3
        } else {
            w
        };
        if WATCH == 1 {
            UnregisterHotKey(h, 44);
        }
        KillTimer(h, 43);
        WATCH = next;
        if w != 0 && SetTimer(h, 43, 15_000, 0) == 0 {
            if next == 1 {
                UnregisterHotKey(h, 44);
            }
            WATCH = 0;
            return 0;
        }
        return if next == 3 { 2 } else { 1 };
    }
    if msg == 0x113 && w == 43 && WATCH == 3 {
        if RegisterHotKey(h, 44, 0x4003, 0x4c) == 0 {
            return 0;
        }
        WATCH = 1;
    }
    let arg = match (msg, l) {
        (0x113, _) if w == 43 && WATCH != 0 && PAUSED == 0 => "/monitor",
        (0x312, _) if w == 44 && WATCH == 1 && PAUSED == 0 => "/accept",
        (0x8001, 0x203) => "/trayopen",
        (0x8001, 0x205) => "/menu",
        (0x113, _) if w == 42 && matches!(PAUSED, 5 | 15 | 30) => {
            KillTimer(h, 42);
            // The one-shot timer has expired. Stay paused until the process
            // actually confirms resume, including when ShellExecute fails.
            PAUSED = 99;
            "/resume"
        }
        _ => return DefWindowProcW(h, msg, w, l),
    };
    // Explorer delegates activation to the icon owner for deliberate mouse input.
    // Pass that right on to the GUI child, never to the background commands.
    if matches!(arg, "/menu" | "/trayopen") {
        // SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE
        SetWindowPos(h, 0, 0, 0, 0, 0, 0x57);
        SetForegroundWindow(h);
    }
    // A background timer or a global hotkey is not a request for the foreground.
    // The shell passes this value to the new process as its first show state.
    let show = match arg {
        "/monitor" | "/accept" | "/resume" => 4, // SW_SHOWNOACTIVATE
        _ => 1,                                  // SW_SHOWNORMAL for deliberate tray interaction
    };
    ShellExecuteW(
        h,
        core::ptr::null(),
        (&raw const EXE).cast(),
        wide::<16>(arg).as_ptr(),
        core::ptr::null(),
        show,
    );
    0
}
/// Entry point of the standalone Windows x64 notification area process.
///
/// # Safety
/// Called once by the Windows loader on the initial thread. All mutable
/// globals and window callbacks must stay on that same message loop thread.
#[no_mangle]
pub unsafe extern "system" fn entry() -> ! {
    let null = core::ptr::null();
    let i = GetModuleHandleW(null);
    let exe_ptr = &raw mut EXE;
    let len = GetModuleFileNameW(0, exe_ptr.cast(), 512) as usize;
    if len == 0 || len > 490 {
        ExitProcess(1)
    }
    // SAFETY: no window or callback exists yet. The exclusive borrow ends
    // before any other code can use the completed executable path.
    let exe = &mut *exe_ptr;
    let Some(pos) = exe
        .get(..len)
        .and_then(|path| path.iter().rposition(|&c| c == 92))
    else {
        ExitProcess(1)
    };
    let Some(tail) = exe.get_mut(pos..) else {
        ExitProcess(1)
    };
    let mut destination = tail.iter_mut();
    for c in "\\happy zapret.exe\0".encode_utf16() {
        let Some(unit) = destination.next() else {
            ExitProcess(1)
        };
        *unit = c;
    }
    let name = wide::<32>("HappyZapret.Idle");
    let class = Class {
        style: 0,
        proc,
        extra: 0,
        window_extra: 0,
        instance: i,
        icon: 0,
        cursor: 0,
        background: 0,
        menu: null,
        name: name.as_ptr(),
    };
    RESTART = RegisterWindowMessageW(wide::<32>("TaskbarCreated").as_ptr());
    if RegisterClassW(&class) == 0 {
        ExitProcess(1)
    }
    // A zero-size, non-activating tool window can receive activation on a
    // deliberate tray click. No taskbar button or visible content is created.
    DATA.hwnd = CreateWindowExW(
        0x80,
        name.as_ptr(),
        null,
        0x80000000,
        0,
        0,
        0,
        0,
        0,
        0,
        i,
        0,
    );
    DATA.size = 976;
    DATA.id = 1;
    DATA.flags = 7;
    DATA.callback = 0x8001;
    DATA.image = ExtractIconW(i, (&raw const EXE).cast(), 0);
    // Keep an exclusive view of the tooltip only while copying its UTF-16
    // text, before Shell_NotifyIconW can send another window message.
    let tip_ptr = &raw mut DATA.tip;
    let tip = &mut *tip_ptr;
    for (unit, c) in tip.iter_mut().zip("happy zapret\0".encode_utf16()) {
        *unit = c;
    }
    if DATA.hwnd == 0 || DATA.image <= 1 || Shell_NotifyIconW(0, &raw const DATA) == 0 {
        ExitProcess(2)
    }
    let mut m = [0u64; 6];
    while GetMessageW(m.as_mut_ptr(), 0, 0, 0) > 0 {
        DispatchMessageW(m.as_ptr());
    }
    quit()
}
