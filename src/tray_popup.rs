//! Native popup tracking lives on a short-lived GUI thread. TrackPopupMenu
//! runs a nested message loop, so it must not consume the app's tray commands,
//! one-shot resume request, monitor hotkey, or notification timers.
use super::*;
use std::sync::{Arc, Mutex};

pub(super) const DONE: u32 = WM_APP + 13;
const OWNER_CLASS: &str = "HappyZapret.TrayMenuOwner";

#[derive(Default)]
struct Session {
    owner: isize,
    cancelled: bool,
    done: bool,
}

pub(super) struct Popup {
    session: Arc<Mutex<Session>>,
    worker: JoinHandle<Result<(TrayMenu, usize)>>,
}

impl Popup {
    pub(super) fn open(h: HWND, app: &mut App) -> Result<Self> {
        let mut point = POINT::default();
        // SAFETY: point is local writable storage.
        ensure!(
            unsafe { GetCursorPos(&mut point) } != 0,
            "Не удалось определить положение курсора"
        );
        let session = Arc::<Mutex<Session>>::default();
        let state = session.clone();
        let dest = h as isize;
        // Anchor before querying the service, even on a slow first launch.
        let current = app.tray_state();
        let snapshot = app.tray_menu(current);
        let worker = thread::Builder::new()
            .name("tray-menu".into())
            .spawn(move || {
                let result = track(&snapshot.items, point, &state, activate);
                state.lock().unwrap_or_else(|e| e.into_inner()).done = true;
                // Notification only. Commands are read exclusively from the joined worker.
                // SAFETY: no borrowed payload, and the UI checks completion independently.
                unsafe {
                    PostMessageW(dest as HWND, DONE, 0, 0);
                }
                result.map(|id| (snapshot, id))
            })?;
        Ok(Self { session, worker })
    }
    pub(super) fn finished(&self) -> bool {
        self.worker.is_finished() || self.session.lock().unwrap_or_else(|e| e.into_inner()).done
    }
    pub(super) fn cancel(&self) {
        let mut state = self.session.lock().unwrap_or_else(|e| e.into_inner());
        state.cancelled = true;
        if state.owner != 0 {
            // SAFETY: the owner is published only on this session, and cleared
            // under this lock by its own thread before DestroyWindow.
            unsafe {
                PostMessageW(state.owner as HWND, WM_CANCELMODE, 0, 0);
            }
        }
    }
    pub(super) fn finish(self) -> Result<(TrayMenu, usize)> {
        let (snapshot, id) = self
            .worker
            .join()
            .map_err(|_| anyhow::anyhow!("Ошибка потока меню"))??;
        let cancelled = self
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancelled;
        Ok((snapshot, if cancelled { 0 } else { id }))
    }
}

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: recursively releases all successfully attached submenus.
        unsafe {
            DestroyMenu(self.0);
        }
    }
}
impl Menu {
    fn from_items(items: &[TrayItem]) -> Result<Self> {
        // SAFETY: all handles are owned on this GUI thread. AppendMenuW copies
        // text. A submenu transfers ownership only after a successful append.
        unsafe {
            let raw = CreatePopupMenu();
            ensure!(!raw.is_null(), "Не удалось создать меню");
            let menu = Menu(raw);
            for item in items {
                let mut flags = if item.enabled { MF_STRING } else { MF_GRAYED };
                if item.checked {
                    flags |= MF_CHECKED;
                }
                let ok = if item.title.is_empty() {
                    AppendMenuW(raw, MF_SEPARATOR, 0, null())
                } else {
                    let title = w(&item.title);
                    if item.children.is_empty() {
                        AppendMenuW(raw, flags, item.id, title.as_ptr())
                    } else {
                        let sub = Self::from_items(&item.children)?;
                        let ok = AppendMenuW(raw, flags | MF_POPUP, sub.0 as usize, title.as_ptr());
                        if ok != 0 {
                            std::mem::forget(sub);
                        }
                        ok
                    }
                };
                ensure!(ok != 0, "Не удалось добавить пункт меню");
            }
            if items.iter().any(|i| i.id == 1) {
                SetMenuDefaultItem(raw, 1, 0);
            }
            Ok(menu)
        }
    }
}

unsafe extern "system" fn owner_proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    // EndMenu affects this thread's menu hierarchy only, including cascades.
    if matches!(msg, WM_CANCELMODE | WM_CLOSE)
        || msg == WM_ACTIVATE && wp & 0xffff == WA_INACTIVE as usize
        || msg == WM_ACTIVATEAPP && wp == 0
    {
        EndMenu();
        if msg == WM_CLOSE {
            return 0;
        }
    }
    DefWindowProcW(h, msg, wp, lp)
}

unsafe fn activate(h: HWND) -> bool {
    // See TrackPopupMenu documentation for taskbar notification icons.
    // Never open a popup in the background if another app got the next click.
    SetForegroundWindow(h);
    GetForegroundWindow() == h
}

fn track(
    items: &[TrayItem],
    point: POINT,
    state: &Mutex<Session>,
    activate_owner: unsafe fn(HWND) -> bool,
) -> Result<usize> {
    let menu = Menu::from_items(items)?;
    // SAFETY: all window and menu operations run on the creating thread.
    // The owner has no taskbar button or visible content, but is a real
    // top-level window even if the main window is hidden or iconic.
    unsafe {
        let name = w(OWNER_CLASS);
        let class = WNDCLASSW {
            hInstance: windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()),
            lpfnWndProc: Some(owner_proc),
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        ensure!(
            RegisterClassW(&class) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS,
            "Не удалось создать класс меню"
        );
        let owner = UiWindow(CreateWindowExW(
            WS_EX_TOOLWINDOW,
            name.as_ptr(),
            null(),
            WS_POPUP,
            point.x,
            point.y,
            0,
            0,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        ));
        let h = owner.0;
        ensure!(!h.is_null(), "Не удалось создать окно меню");
        {
            let mut slot = state.lock().unwrap_or_else(|e| e.into_inner());
            if slot.cancelled {
                return Ok(0);
            }
            slot.owner = h as isize;
        }
        let shown = SetWindowPos(
            h,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let id = if shown != 0 && activate_owner(h) {
            let id = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                h,
                null(),
            );
            PostMessageW(h, WM_NULL, 0, 0);
            id.max(0) as usize
        } else {
            0
        };
        state.lock().unwrap_or_else(|e| e.into_inner()).owner = 0;
        Ok(id)
    }
}

// A relay process started by Explorer can hand its activation right to the
// existing GUI. Never grant this to a background tick or to a class-name match
// from another executable.
pub(super) fn forward_activation(h: HWND, mode: &str) {
    if !matches!(mode, "/menu" | "/trayopen") {
        return;
    }
    // SAFETY: pid and buffer are local outputs. Hold the verified process
    // handle until after granting permission to that PID alone.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(h, &mut pid) == 0 || pid == 0 {
            return;
        }
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        let mut buf = [0u16; 4096];
        let mut n = buf.len() as u32;
        if !process.0.is_null()
            && QueryFullProcessImageNameW(process.0, 0, buf.as_mut_ptr(), &mut n) != 0
            && env::current_exe().is_ok_and(|exe| same(&P::from(string(&buf[..n as usize])), &exe))
        {
            AllowSetForegroundWindow(pid);
        }
    }
}

#[cfg(test)]
#[path = "tray_popup_tests.rs"]
mod tests;
