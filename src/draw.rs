use super::*;
use std::collections::HashMap;
use windows_sys::Win32::Graphics::Gdi::*;
include!("text_art.rs");
pub struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
    scale: f64,
    art_cache: std::cell::RefCell<Option<ArtCache>>,
    fonts: HashMap<(i32, bool, bool), HFONT>,
    #[cfg(all(feature = "terminal", test))]
    pub clipped: Vec<(String, i32, i32)>,
    pub hot: String,
    #[cfg(feature = "terminal")]
    pub accent: u32,
    pub hits: Vec<(RECT, String)>,
}
fn rect(x: i32, y: i32, width: i32, height: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}
// Prototype colours carry an explicit tag. GDI expects COLORREF (BGR).
fn ink(n: u32) -> u32 {
    #[cfg(feature = "terminal")]
    if n > 255 {
        return (n & 0x00ff_ffff).swap_bytes() >> 8;
    }
    gray(n)
}
fn gray(n: u32) -> u32 {
    n * 0x10101
}
pub fn area() -> RECT {
    unsafe {
        let mut a = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut a as *mut RECT).cast(), 0);
        a
    }
}
impl Canvas {
    #[cfg(test)]
    pub fn new(width: i32, height: i32) -> Self {
        Self::for_window(null_mut(), width, height)
    }
    pub(super) fn fit(width: i32, height: i32, dpi: u32, work_width: i32, work_height: i32) -> f64 {
        (dpi as f64 / 96.)
            .min((work_height - 8).max(1) as f64 / height as f64)
            .min(work_width.max(1) as f64 / width as f64)
    }
    pub fn for_window(h: HWND, width: i32, height: i32) -> Self {
        unsafe {
            use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
            let mut mon = MONITORINFO::default();
            mon.cbSize = size_of::<MONITORINFO>() as u32;
            let info = !h.is_null() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mon) != 0;
            let a = if info { mon.rcWork } else { area() };
            let dpi = if info { GetDpiForWindow(h) } else { 0 };
            let dpi = if dpi == 0 { GetDpiForSystem() } else { dpi };
            Self::scaled(width, height, Self::fit(width, height, dpi, a.right - a.left, a.bottom - a.top))
        }
    }
    pub(super) fn scaled(width: i32, height: i32, scale: f64) -> Self {
        unsafe {
            let (width, height) = (
                (width as f64 * scale).round() as i32,
                (height as f64 * scale).round() as i32,
            );
            let dc = CreateCompatibleDC(null_mut());
            let mut info = BITMAPINFO::default();
            let h = &mut info.bmiHeader;
            h.biSize = size_of::<BITMAPINFOHEADER>() as _;
            h.biWidth = width;
            h.biHeight = -height;
            h.biPlanes = 1;
            h.biBitCount = 32;
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bits.is_null());
            let prev = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as _);
            Self {
                dc,
                bmp,
                prev,
                bits: bits.cast(),
                width,
                height,
                scale,
                art_cache: Default::default(),
                fonts: HashMap::new(),
                #[cfg(all(feature = "terminal", test))]
                clipped: vec![],
                hot: String::new(),
                #[cfg(feature = "terminal")]
                accent: 255,
                hits: vec![],
            }
        }
    }
    fn z(&self, n: i32) -> i32 {
        (self.scale * n as f64).round() as i32
    }
    pub fn start(&mut self) {
        self.hits.clear();
        #[cfg(all(feature = "terminal", test))]
        self.clipped.clear();
        unsafe { std::ptr::write_bytes(self.bits, 0, (self.width * self.height) as usize) }
    }
    pub fn slider(&self, x: i32, limit: u32) -> u32 {
        let width = (self.z(305) - self.z(163)).max(1);
        let dx = (x - self.z(163)).clamp(0, width) as u32;
        ((dx * (limit / 5) + width as u32 / 2) / width as u32) * 5
    }
    pub fn hit(&self, x: i32, y: i32) -> String {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|p| p.1.clone())
            .unwrap_or_default()
    }
    // Scale both edges together so adjacent controls share the same pixel boundary.
    fn bounds(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        let left = self.z(x);
        let top = self.z(y);
        RECT {
            left,
            top,
            right: self.z(x + w).max(left + 1),
            bottom: self.z(y + h).max(top + 1),
        }
    }
    pub fn target(&mut self, x: i32, y: i32, a: i32, b: i32, id: &str) {
        self.hits.push((self.bounds(x, y, a, b), id.into()))
    }
    pub fn fill(&self, x: i32, y: i32, a: i32, b: i32, n: u32) {
        unsafe {
            let brush = CreateSolidBrush(ink(n));
            FillRect(self.dc, &self.bounds(x, y, a, b), brush);
            DeleteObject(brush);
        }
    }
    pub fn text(
        &mut self,
        x: i32,
        y: i32,
        a: i32,
        size: i32,
        t: &str,
        color: u32,
        mono: bool,
        bold: bool,
        align: u32,
    ) {
        let sz = self.z(size);
        unsafe {
            let font = *self.fonts.entry((sz, mono, bold)).or_insert_with(|| {
                CreateFontW(
                    -sz,
                    0,
                    0,
                    0,
                    if bold {
                        if mono {
                            700
                        } else {
                            600
                        }
                    } else {
                        400
                    },
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    if cfg!(feature="terminal"){4}else{5},
                    0,
                    w(if mono { "Consolas" } else { "Segoe UI" }).as_ptr(),
                )
            });
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, ink(color));
            let mut b = w(caption(t));
            #[cfg(all(feature = "terminal", test))]
            {
                let mut extent = SIZE::default();
                if GetTextExtentPoint32W(self.dc,b.as_ptr(),b.len() as i32 - 1,&mut extent)!=0
                    && extent.cx > self.z(a) {
                    self.clipped.push((caption(t), extent.cx, self.z(a)));
                }
            }
            DrawTextW(
                self.dc,
                b.as_mut_ptr(),
                -1,
                &mut rect(self.z(x), self.z(y), self.z(a), self.z(size + 6)),
                align | DT_NOPREFIX | DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER,
            );
            SelectObject(self.dc, old);
        }
    }
    pub fn t(&mut self, x: i32, y: i32, a: i32, size: i32, t: &str) {
        self.text(x, y, a, size, t, 255, true, false, 0)
    }
    pub fn label(&mut self, x: i32, y: i32, a: i32, size: i32, t: &str) {
        self.text(x, y, a, size, t, 249, false, false, 0)
    }
    pub fn button(&mut self, x: i32, y: i32, a: i32, b: i32, t: &str, id: &str, style: i32) {
        self.target(x, y, a, b, id);
        let hot = self.hot == id && !id.is_empty();
        #[cfg(feature = "terminal")]
        if self.accent > 255 && style == 2 && !t.is_empty() {
            self.link_text(x, y, a, b, t, id, 1);
            return;
        }
        if style != 2 {
            self.fill(x, y, a, b, if style == 1 { 230 } else { 90 });
            self.fill(
                x + 1,
                y + 1,
                a - 2,
                b - 2,
                if hot {
                    74
                } else if style == 1 {
                    38
                } else {
                    10
                },
            )
        } else if hot {
            self.fill(x, y, a, b, 54)
        }
        let sz = if style == 2 { 13 } else { 14 };
        self.text(
            x + 3,
            y + (b - sz - 6) / 2,
            a - 6,
            sz,
            t,
            if id.is_empty() { 135 } else { 255 },
            false,
            true,
            DT_CENTER,
        )
    }
    // Draw both controls with the same stroke width regardless of font substitution.
    pub fn window_button(&mut self, x: i32, y: i32, height: i32, id: &str) {
        self.button(
            x,
            y,
            40,
            height,
            "",
            if id == "back" { "close" } else { id },
            2,
        );
        let half = self.z(6).max(3);
        let cx = self.z(x + 20);
        let cy = self.z(y + height / 2);
        let r = self.scale as f32 * 0.85;
        unsafe {
            GdiFlush();
            for j in -half..half + if id == "back" { 0 } else { 1 } {
                for i in -half..=half {
                    let distance = if matches!(id, "min" | "back") {
                        let shaft = (j as f32 + 0.5).abs();
                        if id == "back" && i <= 0 {
                            shaft.min(
                                ((i + half) as f32 - shaft).abs() * std::f32::consts::FRAC_1_SQRT_2,
                            )
                        } else {
                            shaft
                        }
                    } else {
                        (i.abs() - j.abs()).abs() as f32 * std::f32::consts::FRAC_1_SQRT_2
                    };
                    let coverage = (r + 0.5 - distance).clamp(0., 1.);
                    if coverage > 0.
                        && (0..self.width).contains(&(cx + i))
                        && (0..self.height).contains(&(cy + j))
                    {
                        let pixel = self.bits.add(((cy + j) * self.width + cx + i) as usize);
                        let v = (*pixel & 255) as f32;
                        *pixel = gray((v + (255. - v) * coverage) as u32);
                    }
                }
            }
        }
    }
    pub fn icon(&self, x: i32, y: i32, n: i32) {
        unsafe {
            let icon = LoadIconW(
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()),
                1usize as _,
            );
            DrawIconEx(
                self.dc,
                self.z(x),
                self.z(y),
                icon,
                self.z(n),
                self.z(n),
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
    }
    pub fn girl(&self, art: &Art, x: i32, y: i32, frame: usize, width: i32) {
        unsafe {
            GdiFlush();
            let (w, h) = (self.z(width), self.z(width * 5 / 6));
            let key = (art.mask, w, h);
            let mut cache = self.art_cache.borrow_mut();
            if cache.as_ref().map(|c| c.key) != Some(key) {
                *cache = Some(ArtCache {
                    key,
                    frames: art.render(w as usize, h as usize),
                });
            }
            let frames = &cache.as_ref().unwrap().frames;
            let f = &frames[frame % frames.len()];
            let (left, top) = (self.z(x), self.z(y));
            for j in 0..h {
                if !(0..self.height).contains(&(top + j)) {
                    continue;
                }
                for i in 0..w {
                    if (0..self.width).contains(&(left + i)) {
                        *self.bits.add(((top + j) * self.width + left + i) as usize) =
                            gray(f[(j * w + i) as usize] as u32);
                    }
                }
            }
        }
    }
    // Only the compact/full switch needs a resize. Keep the current monitor and origin.
    pub fn resize_at_current_position(&self, h: HWND) {
        unsafe {
            let mut r = RECT::default();
            let mut mon = MONITORINFO::default();
            mon.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetWindowRect(h, &mut r) == 0 {
                return;
            }
            if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mon) != 0 {
                let a = mon.rcWork;
                r.left = r.left.clamp(a.left, (a.right - self.width).max(a.left));
                r.top = r.top.clamp(a.top, (a.bottom - self.height).max(a.top));
            }
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                self.width,
                self.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    pub fn place(&self, h: HWND, pop: bool) {
        unsafe {
            let a = area();
            let (x, y) = if pop {
                (a.right - self.width - 18, a.bottom - self.height - 18)
            } else {
                (
                    (a.left + a.right - self.width) / 2,
                    (a.top + a.bottom - self.height) / 2,
                )
            };
            SetWindowPos(
                h,
                if pop { HWND_TOPMOST } else { HWND_TOP },
                x,
                y,
                self.width,
                self.height,
                SWP_NOACTIVATE,
            );
        }
    }
    pub fn show(&self, h: HWND, alpha: u32, fade: u8) {
        self.present(h, alpha, fade, None)
    }
    pub fn show_art(&self, h: HWND, alpha: u32, (x, y, w, hgt): (i32, i32, i32, i32)) {
        self.present(h, alpha, 255, Some(self.bounds(x, y, w, hgt)))
    }
    fn present(&self, h: HWND, alpha: u32, fade: u8, dirty: Option<RECT>) {
        unsafe {
            GdiFlush();
            let bits =
                std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize);
            let area = dirty.unwrap_or(rect(0, 0, self.width, self.height));
            for y in area.top..area.bottom {
                let row = &mut bits
                    [(y * self.width + area.left) as usize..(y * self.width + area.right) as usize];
                for p in row.iter_mut() {
                    #[cfg(feature = "terminal")]
                    if self.accent > 255 {
                        let rgb = *p & 0x00ff_ffff;
                        let v = (rgb & 255).max((rgb >> 8) & 255).max(rgb >> 16);
                        *p = rgb | ((alpha + (255 - alpha) * v / 255) << 24);
                        continue;
                    }
                    let v = *p & 255;
                    *p = gray(v) | ((alpha + (255 - alpha) * v / 255) << 24);
                }
                if dirty.is_none() {
                    let border = gray(90) | ((alpha + (255 - alpha) * 90 / 255) << 24);
                    if y == 0 || y == self.height - 1 {
                        row.fill(border)
                    } else {
                        row[0] = border;
                        row[self.width as usize - 1] = border
                    }
                }
            }
            let blend = BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: fade,
                AlphaFormat: 1,
            };
            let size = SIZE {
                cx: self.width,
                cy: self.height,
            };
            if let Some(region) = dirty {
                let origin = POINT::default();
                let info = UPDATELAYEREDWINDOWINFO {
                    cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                    psize: &size,
                    hdcSrc: self.dc,
                    pptSrc: &origin,
                    pblend: &blend,
                    dwFlags: ULW_ALPHA,
                    prcDirty: &region,
                    ..Default::default()
                };
                if UpdateLayeredWindowIndirect(h, &info) != 0 {
                    return;
                }
            }
            UpdateLayeredWindow(
                h,
                null_mut(),
                null(),
                &size,
                self.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.prev);
            for &font in self.fonts.values() {
                DeleteObject(font);
            }
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: HWND, key: u32, value: *const i32, size: u32) -> i32;
    fn DwmExtendFrameIntoClientArea(h: HWND, margins: *const [i32; 4]) -> i32;
}
unsafe fn layered(h: HWND, enabled: bool) {
    let flags = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    let next = if enabled {
        flags | WS_EX_LAYERED
    } else {
        flags & !WS_EX_LAYERED
    };
    if next != flags {
        SetWindowLongW(h, GWL_EXSTYLE, next as i32);
        SetWindowPos(
            h,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
}
use windows::{
    core::Interface,
    Win32::System::WinRT::{
        Composition::ICompositorDesktopInterop, CreateDispatcherQueueController,
        DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
    },
    UI::Composition::{Compositor, Desktop::DesktopWindowTarget, SpriteVisual},
};

#[path = "blur.rs"]
mod blur;
struct Backdrop {
    effect: Option<windows::UI::Composition::CompositionEffectBrush>,
    child: HWND,
    visual: SpriteVisual,
    _target: DesktopWindowTarget,
    _compositor: Compositor,
    _queue: Option<windows::System::DispatcherQueueController>,
}
impl Backdrop {
    unsafe fn attach(h: HWND) -> Result<Self> {
        const HOST_BACKDROP: i32 = 17;
        windows::core::HRESULT(DwmSetWindowAttribute(h, HOST_BACKDROP as u32, &1, 4)).ok()?;
        let queue = if windows::System::DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            Some(CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })?)
        };
        let comp = Compositor::new()?;
        let interop: ICompositorDesktopInterop = comp.cast()?;
        layered(h, false);
        windows::core::HRESULT(DwmExtendFrameIntoClientArea(h, &[-1; 4])).ok()?;
        // A live switch from layered glass can leave its last bitmap in
        // the redirected parent. Clear that alpha before attaching the child.
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        let dc = GetDC(h);
        PatBlt(dc, 0, 0, r.right, r.bottom, BLACKNESS);
        ReleaseDC(h, dc);
        let target =
            interop.CreateDesktopWindowTarget(windows::Win32::Foundation::HWND(h), false)?;
        let visual = comp.CreateSpriteVisual()?;
        visual.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1., Y: 1. })?;
        let host = comp.CreateHostBackdropBrush()?;
        let effect = blur::create(&comp, &host).ok();
        if let Some(brush) = &effect {
            visual.SetBrush(brush)?;
        } else {
            visual.SetBrush(&host)?;
        }
        visual.SetOpacity(0.)?;
        target.SetRoot(&visual)?;
        // Mouse input, capture, keyboard and taskbar identity stay on the parent.
        let child = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            w("STATIC").as_ptr(),
            null(),
            WS_VISIBLE | WS_CHILD,
            0,
            0,
            1,
            1,
            h,
            null_mut(),
            null_mut(),
            null(),
        );
        ensure!(!child.is_null(), "нет слоя интерфейса");
        Ok(Self {
            child,
            effect,
            visual,
            _target: target,
            _compositor: comp,
            _queue: queue,
        })
    }
}
#[derive(Default)]
pub struct Surface {
    backdrop: Option<Backdrop>,
    failed: bool,
    last: Option<(usize, u8)>,
}
impl Surface {
    // Zero opacity hides the visual but does not restore WS_EX_LAYERED on its parent.
    pub fn has_backdrop(&self) -> bool {
        self.backdrop.is_some()
    }
    pub fn available(&self) -> bool {
        !self.failed
    }
    pub fn target(&mut self, h: HWND, strength: usize, fade: u8) -> HWND {
        if self.last != Some((strength, fade)) {
            if strength > 0 && self.backdrop.is_none() && !self.failed {
                match unsafe { Backdrop::attach(h) } {
                    Ok(layer) => self.backdrop = Some(layer),
                    Err(_) => unsafe {
                        DwmExtendFrameIntoClientArea(h, &[0; 4]);
                        layered(h, true);
                        self.failed = true;
                    },
                }
            }
            if let Some(b) = &self.backdrop {
                // HostBackdrop is already blurred. Fade it in only at low strengths.
                if let Some(effect) = &b.effect {
                    if self.last.map(|v| v.0) != Some(strength) {
                        let _ = blur::apply(effect, strength);
                    }
                }
                let amount = (strength as f32 / 30.).min(1.) * (fade as f32 / 255.);
                if b.visual.SetOpacity(amount).is_err() {
                    let _ = b.visual.SetOpacity(0.);
                    self.failed = true;
                }
            }
            self.last = Some((strength, fade));
        }
        self.backdrop.as_ref().map_or(h, |b| b.child)
    }
}
#[cfg(test)]
impl Canvas {
    pub fn pixels(&self) -> Vec<u8> {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize)
                .iter()
                .map(|p| *p as u8)
                .collect()
        }
    }
    pub fn capture_strip(&mut self, src: HDC, y: i32) {
        unsafe {
            BitBlt(self.dc, 0, y, 320, 100, src, 200, 260, SRCCOPY);
        }
    }
    pub fn snap(&self, name: &str) {
        unsafe {
            GdiFlush();
            let mut data = vec![];
            for p in std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize) {
                let v = p & 255;
                let n = (v + (255 - v) * 62 / 255) as u8;
                data.extend([n, n, n])
            }
            let mut enc = png::Encoder::new(
                fs::File::create(format!("target/{name}.png")).unwrap(),
                self.width as _,
                self.height as _,
            );
            enc.set_color(png::ColorType::Rgb);
            enc.write_header().unwrap().write_image_data(&data).unwrap();
        }
    }
}

include!("starfield.rs");
#[cfg(feature = "terminal")]
include!("terminal_draw.rs");

#[test]
fn art_at_display_scales() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut c = Canvas::scaled(260, 218, scale);
        for w in [216, 106, 98, 192, 204] {
            for art in [Art::load(), Art::mask()] {
                for frame in 0..if art.mask { 1 } else { 8 } {
                    c.start();
                    c.girl(&art, 10, 10, frame, w);
                    assert!(c.inside(9, 9, 11 + w, 11 + w * 5 / 6));
                }
            }
        }
        for width in [192, 106, 98] {
            for i in 0..80 {
                c.start();
                c.starfield(10, 10, width, i as f64 / 10.);
                assert!(c.inside(9, 9, 11 + width, 11 + width * 5 / 6));
            }
        }
    }
}
