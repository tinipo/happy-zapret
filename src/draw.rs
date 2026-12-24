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
    pub hot: String,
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
    pub fn new(width: i32, height: i32) -> Self {
        unsafe {
            let a = area();
            let scale = (windows_sys::Win32::UI::HiDpi::GetDpiForSystem() as f64 / 96.)
                .min((a.bottom - a.top - 8) as f64 / height as f64)
                .min((a.right - a.left) as f64 / width as f64);
            Self::scaled(width, height, scale)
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
                hot: String::new(),
                hits: vec![],
            }
        }
    }
    fn z(&self, n: i32) -> i32 {
        (self.scale * n as f64).round() as i32
    }
    pub fn start(&mut self) {
        self.hits.clear();
        unsafe { std::ptr::write_bytes(self.bits, 0, (self.width * self.height) as usize) }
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
            let brush = CreateSolidBrush(gray(n));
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
                    5,
                    0,
                    w(if mono { "Consolas" } else { "Segoe UI" }).as_ptr(),
                )
            });
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, gray(color));
            let mut b = w(t);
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
#[repr(C)]
struct Attr {
    key: i32,
    p: *mut i32,
    size: usize,
}
pub fn glass(h: HWND, mode: usize, blur: usize) {
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::*;
        if let Some(f) = GetProcAddress(
            GetModuleHandleW(w("user32.dll").as_ptr()),
            c"SetWindowCompositionAttribute".as_ptr().cast(),
        ) {
            let set: unsafe extern "system" fn(HWND, *mut Attr) -> i32 = std::mem::transmute(f);
            let mut a: [i32; 4] = if mode != 0 || blur == 0 {
                [0; 4]
            } else if blur == 1 {
                [3, 0, 0, 0]
            } else {
                [4, 0, 0x50000000, 0]
            };
            let ok = set(
                h,
                &mut Attr {
                    key: 19,
                    p: a.as_mut_ptr(),
                    size: 16,
                },
            );
            if ok == 0 && a[0] == 4 {
                a[0] = 3;
                set(
                    h,
                    &mut Attr {
                        key: 19,
                        p: a.as_mut_ptr(),
                        size: 16,
                    },
                );
            }
        }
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
