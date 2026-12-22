#![no_std]
#![no_main]
#![windows_subsystem = "windows"]
// x64 only. Keep the resident loop free of timers, network activity and the CLR.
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
    fn SetForegroundWindow(h: H) -> i32;
    fn GetCursorPos(p: *mut i32) -> i32;
    fn CreatePopupMenu() -> H;
    fn AppendMenuW(m: H, f: u32, id: usize, t: Ptr) -> i32;
    fn TrackPopupMenu(m: H, f: u32, x: i32, y: i32, r: i32, h: H, p: H) -> i32;
    fn DestroyMenu(m: H) -> i32;
    fn PostMessageW(h: H, msg: u32, w: usize, l: H) -> i32;
}
#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn Shell_NotifyIconW(action: u32, data: *const Icon) -> i32;
    fn ExtractIconW(i: H, path: Ptr, index: u32) -> H;
    fn ShellExecuteW(h: H, op: Ptr, file: Ptr, arg: Ptr, dir: Ptr, show: i32) -> H;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(3) }
}
static mut DATA: Icon = unsafe { core::mem::zeroed() };
static mut EXE: [u16; 512] = [0; 512];
static mut RESTART: u32 = 0;
fn wide<const N: usize>(s: &str) -> [u16; N] {
    let mut out = [0; N];
    for (p, c) in out.iter_mut().zip(s.encode_utf16()) {
        *p = c
    }
    out
}
unsafe fn quit() -> ! {
    Shell_NotifyIconW(2, &raw const DATA);
    ExitProcess(0)
}
unsafe extern "system" fn proc(h: H, msg: u32, w: usize, l: H) -> H {
    if msg == 16 {
        quit()
    }
    if msg != 0 && msg == RESTART {
        Shell_NotifyIconW(0, &raw const DATA);
        return 0;
    }
    if msg != 0x8001 {
        return DefWindowProcW(h, msg, w, l);
    }
    let choice = match l {
        0x203 => 1,
        0x205 => {
            let mut p = [0; 2];
            GetCursorPos(p.as_mut_ptr());
            let m = CreatePopupMenu();
            for (i, t) in ["Открыть", "Проверить", "Подобрать ALT", "Выход"]
                .iter()
                .enumerate()
            {
                AppendMenuW(m, 0, i + 1, wide::<32>(t).as_ptr());
            }
            SetForegroundWindow(h);
            let id = TrackPopupMenu(m, 0x102, p[0], p[1], 0, h, 0);
            DestroyMenu(m);
            PostMessageW(h, 0, 0, 0);
            id
        }
        _ => 0,
    };
    let arg = match choice {
        1 => "/trayopen",
        2 => "/traycheck",
        3 => "/trayscan",
        4 => "/trayexit",
        _ => return 0,
    };
    ShellExecuteW(
        h,
        core::ptr::null(),
        (&raw const EXE).cast(),
        wide::<16>(arg).as_ptr(),
        core::ptr::null(),
        1,
    );
    0
}
#[no_mangle]
pub unsafe extern "system" fn entry() -> ! {
    let null = core::ptr::null();
    let i = GetModuleHandleW(null);
    let len = GetModuleFileNameW(0, (&raw mut EXE).cast(), 512) as usize;
    if len == 0 || len > 490 {
        ExitProcess(1)
    }
    let mut pos = len;
    while pos > 0 && EXE[pos - 1] != 92 {
        pos -= 1
    }
    if pos == 0 {
        ExitProcess(1)
    }
    for c in "happy zapret.exe\0".encode_utf16() {
        EXE[pos] = c;
        pos += 1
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
    DATA.hwnd = CreateWindowExW(0, name.as_ptr(), null, 0, 0, 0, 0, 0, 0, 0, i, 0);
    DATA.size = 976;
    DATA.id = 1;
    DATA.flags = 7;
    DATA.callback = 0x8001;
    DATA.image = ExtractIconW(i, (&raw const EXE).cast(), 0);
    for (j, c) in "happy zapret".encode_utf16().enumerate() {
        DATA.tip[j] = c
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
