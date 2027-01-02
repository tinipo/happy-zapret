//! A non-activating layered popup can coexist with fullscreen presentation.
//! Attaching a DWM host backdrop changes the window type even with opacity zero.
use super::*;
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};

pub(super) const CLASS: &str = "HappyZapret.Toast2";

fn covers(client: RECT, monitor: RECT) -> bool {
    client.left <= monitor.left
        && client.top <= monitor.top
        && client.right >= monitor.right
        && client.bottom >= monitor.bottom
}

// Use physical screen coordinates after placing the toast. The taskbar work
// area, the game's render resolution and the monitor bounds can all differ.
unsafe fn fullscreen_at(popup: HWND) -> bool {
    let active = GetForegroundWindow();
    if active.is_null() {
        return true; // focus or display mode is in transition
    }
    if active == GetDesktopWindow() || active == GetShellWindow() {
        return false;
    }
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut client = RECT::default();
    let mut origin = POINT::default();
    if GetMonitorInfoW(
        MonitorFromWindow(popup, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    ) == 0
        || GetClientRect(active, &mut client) == 0
        || ClientToScreen(active, &mut origin) == 0
    {
        return true;
    }
    client.left = origin.x;
    client.top = origin.y;
    client.right += origin.x;
    client.bottom += origin.y;
    covers(client, monitor.rcMonitor)
}

#[derive(Default)]
pub(super) struct ToastSurface {
    surface: Surface,
    suppress_blur: bool,
}

impl ToastSurface {
    pub(super) fn release_on_black(&mut self, popup: HWND) -> bool {
        if !self.surface.has_backdrop() && self.surface.available() {
            return false;
        }
        self.surface.release_on_black(popup);
        true
    }

    pub(super) fn alpha(&self, requested: u32, blur: usize) -> u32 {
        if blur > 0 && (self.suppress_blur || !self.surface.available()) {
            255
        } else {
            requested
        }
    }

    pub(super) fn dismiss(&mut self) {
        self.suppress_blur = false;
    }

    pub(super) unsafe fn target(
        &mut self,
        ui: &UiComposition,
        popup: &mut HWND,
        canvas: &Canvas,
        blur: usize,
        fade: u8,
    ) -> Result<HWND> {
        // Check before the first frame and while a blurred toast is visible,
        // in case the user returns to a game during a long notification.
        if !self.suppress_blur && (blur > 0 || self.surface.has_backdrop()) && fullscreen_at(*popup)
        {
            self.suppress_blur = true;
            support::event("уведомление · защита фокуса · без размытия");
        }
        if !self.suppress_blur {
            return Ok(self.surface.target(ui, *popup, blur, fade));
        }
        if self.surface.has_backdrop() {
            // A previous desktop toast attached a compositor and a child HWND.
            // Reusing that host can force the game out of fullscreen again.
            let fresh = create(CLASS, true);
            ensure!(!fresh.is_null(), "Не удалось создать окно уведомления");
            self.surface = Surface::default();
            DestroyWindow(*popup);
            *popup = fresh;
            canvas.place(fresh, true);
        }
        Ok(*popup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn fullscreen_uses_monitor_bounds_not_the_work_area_or_render_size() {
        for width in [1920, 2560, 3840] {
            let screen = rect(0, 0, width, 1440);
            assert!(covers(screen, screen));
            assert!(covers(rect(-8, -8, width + 8, 1448), screen));
            assert!(!covers(rect(0, 0, width, 1392), screen));
            assert!(!covers(rect(0, 40, width, 1440), screen));
            assert!(!covers(rect(120, 0, width + 120, 1440), screen));
        }
    }

    #[test]
    fn fullscreen_on_another_monitor_does_not_disable_blur() {
        let left = rect(-1920, -80, 0, 1000);
        let right = rect(0, 0, 2560, 1440);
        assert!(covers(left, left));
        assert!(!covers(left, right));
        assert!(!covers(right, left));
        assert!(covers(rect(-1920, -80, 2560, 1440), left));
    }

    #[test]
    #[ignore = "requires an interactive desktop with host backdrop support"]
    fn reused_toast_drops_the_old_host_and_can_blur_again() -> Result<()> {
        // SAFETY: The test creates and owns the popup on this thread. After
        // recreation only the replacement HWND is used as a live window.
        unsafe {
            let ui = UiComposition::new();
            let mut popup = create(CLASS, true);
            assert!(!popup.is_null());
            let canvas = Canvas::scaled(448, 224, 1.);
            canvas.place(popup, true);
            let mut toast = ToastSurface::default();
            let old = popup;
            let child = toast.surface.target(&ui, old, 65, 255);
            assert!(toast.surface.has_backdrop() && child != old);
            toast.suppress_blur = true;
            assert_eq!(toast.alpha(95, 65), 255);
            assert_eq!(toast.alpha(95, 0), 95);
            let target = toast.target(&ui, &mut popup, &canvas, 65, 0)?;
            assert_eq!(target, popup);
            assert_ne!(popup, old);
            assert_eq!(IsWindow(old), 0);
            assert_eq!(IsWindow(child), 0);
            let flags = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            assert_eq!(GetWindowLongW(popup, GWL_EXSTYLE) as u32 & flags, flags);
            for fade in [30, 255, 0] {
                assert_eq!(toast.target(&ui, &mut popup, &canvas, 65, fade)?, target);
                assert!(!toast.surface.has_backdrop());
            }
            toast.dismiss();
            assert!(!toast.suppress_blur);
            assert_eq!(toast.alpha(95, 65), 95);
            let child = toast.surface.target(&ui, popup, 65, 255);
            assert!(toast.surface.has_backdrop() && child != popup);
            drop(toast);
            DestroyWindow(popup);
        }
        Ok(())
    }
}
