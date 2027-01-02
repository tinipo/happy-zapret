//! Test-only notification icon. Its callbacks and lifetime belong exclusively
//! to this demo HWND. It does not start the installed tray or register a hotkey.
use super::*;

const CALLBACK: u32 = WM_APP + 14;
pub(super) const RESTORE: u32 = WM_APP + 15;
static TASKBAR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

pub(super) unsafe fn dispatch(h: HWND, msg: u32, wp: usize, lp: isize) -> bool {
    if msg == CALLBACK && wp == 3 {
        let command = match lp as u32 {
            WM_RBUTTONUP => 6,
            WM_LBUTTONDBLCLK => 1,
            _ => return true,
        };
        PostMessageW(h, SIGNAL, command, 0);
        return true;
    }
    if msg != 0 && TASKBAR.get() == Some(&msg) {
        PostMessageW(h, RESTORE, 0, 0);
        return true;
    }
    false
}

pub(super) struct Icon {
    data: NOTIFYICONDATAW,
    owned: HICON,
}

impl Icon {
    pub(super) fn install(h: HWND) -> Self {
        // A mint terminal prompt distinguishes the test from the installed stars.
        let mut pixels = [0xff101416u32; 16 * 16];
        for y in 3..=11 {
            let x = 3 + (4i32 - (y as i32 - 7).abs()) as usize;
            pixels[y * 16 + x..y * 16 + x + 2].fill(0xff93f1ca);
        }
        pixels[11 * 16 + 8..11 * 16 + 14].fill(0xff93f1ca);
        pixels[12 * 16 + 8..12 * 16 + 14].fill(0xff93f1ca);
        // SAFETY: CreateIcon copies one 16×16 1-bit AND mask and one 32-bit
        // XOR bitmap. Shell_NotifyIconW copies the initialized structure.
        unsafe {
            let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
            let owned = CreateIcon(
                module,
                16,
                16,
                1,
                32,
                [0u8; 32].as_ptr(),
                pixels.as_ptr().cast(),
            );
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: h,
                uID: 3,
                uFlags: NIF_MESSAGE | NIF_TIP | NIF_ICON,
                uCallbackMessage: CALLBACK,
                hIcon: if owned.is_null() {
                    LoadIconW(module, 1usize as _)
                } else {
                    owned
                },
                ..Default::default()
            };
            for (dst, src) in data
                .szTip
                .iter_mut()
                .zip("happy zapret · тест 03 · демо".encode_utf16())
            {
                *dst = src;
            }
            TASKBAR.get_or_init(|| RegisterWindowMessageW(w("TaskbarCreated").as_ptr()));
            let icon = Self { data, owned };
            icon.restore();
            icon
        }
    }
    pub(super) fn restore(&self) {
        // SAFETY: the preview window and its icon are still live.
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &self.data);
        }
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: drop precedes HWND destruction. Shared fallback icons are borrowed.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            if !self.owned.is_null() {
                DestroyIcon(self.owned);
            }
        }
    }
}
