use super::*;
use std::collections::HashMap;
use windows_sys::Win32::Graphics::Gdi::*;
include!("text_art.rs");
#[path = "button_type.rs"]
mod button_type;
#[cfg(test)]
#[path = "compositing_tests.rs"]
mod compositing_tests;
#[path = "typography.rs"]
mod typography;
pub struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
    pub(super) scale: f64,
    labels: button_type::Cache,
    art_cache: std::cell::RefCell<Option<ArtCache>>,
    fonts: HashMap<(i32, typography::Face), HFONT>,
    #[cfg(all(feature = "terminal", test))]
    pub clipped: Vec<(String, i32, i32)>,
    pub hot: String,
    #[cfg(feature = "terminal")]
    pub accent: u32,
    #[cfg(feature = "terminal")]
    pub expanded_toast: bool,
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
// Accent colours carry an explicit tag. GDI expects COLORREF (BGR).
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
// The text canvas is mostly black, with the original premultiplied glyph
// coverage in RGB. On x64 four pixels share the same exact /255 operation.
fn encode_color(row: &mut [u32], alpha: u32) {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let row = {
        use std::arch::x86_64::*;
        let (blocks, tail) = row.as_chunks_mut::<4>();
        // SAFETY: unaligned loads/stores cover exactly one four-pixel chunk.
        // Every intermediate in the low u16 is at most 65025 + 255.
        unsafe {
            let mask = _mm_set1_epi32(0xffffff);
            let scale = _mm_set1_epi16((255 - alpha) as i16);
            let base = _mm_set1_epi32(alpha as i32);
            for p in blocks {
                let rgb = _mm_and_si128(_mm_loadu_si128(p.as_ptr().cast()), mask);
                let peak = _mm_max_epu8(rgb, _mm_srli_epi32::<8>(rgb));
                let peak = _mm_max_epu8(peak, _mm_srli_epi32::<16>(rgb));
                let product = _mm_mullo_epi16(_mm_and_si128(peak, _mm_set1_epi32(255)), scale);
                let biased = _mm_add_epi16(product, _mm_set1_epi16(1));
                let q = _mm_srli_epi16::<8>(_mm_add_epi16(biased, _mm_srli_epi16::<8>(product)));
                let a = _mm_slli_epi32::<24>(_mm_add_epi32(q, base));
                _mm_storeu_si128(p.as_mut_ptr().cast(), _mm_or_si128(rgb, a));
            }
        }
        tail
    };
    for p in row {
        let rgb = *p & 0x00ff_ffff;
        let v = (rgb & 255).max((rgb >> 8) & 255).max(rgb >> 16);
        *p = rgb | ((alpha + (255 - alpha) * v / 255) << 24);
    }
}

// Clip once per frame. The art cache stays at one byte per pixel, even at 200% DPI.
fn blit_gray(dst: &mut [u32], stride: usize, src: &[u8], w: usize, left: i32, top: i32) {
    let (sx, dx) = (left.saturating_neg().max(0) as usize, left.max(0) as usize);
    let (sy, dy) = (top.saturating_neg().max(0) as usize, top.max(0) as usize);
    let width = w.saturating_sub(sx).min(stride.saturating_sub(dx));
    if width == 0 {
        return;
    }
    let source = src.chunks_exact(w).skip(sy);
    let target = dst.chunks_exact_mut(stride).skip(dy);
    for (row, output) in source.zip(target) {
        let Some(tail) = row.get(sx..sx + width) else {
            continue;
        };
        let Some(rest) = output.get_mut(dx..dx + width) else {
            continue;
        };
        #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
        let (tail, rest) = {
            use std::arch::x86_64::*;
            let (blocks, tail) = tail.as_chunks::<8>();
            let (out, rest) = rest.as_chunks_mut::<8>();
            for (d, v) in out.iter_mut().zip(blocks) {
                // SAFETY: SSE2 is enabled on this target. Each chunk has exactly
                // 8 input bytes and 8 output pixels. All accesses are unaligned.
                unsafe {
                    let bytes = _mm_loadl_epi64(v.as_ptr().cast());
                    let bg = _mm_unpacklo_epi8(bytes, bytes);
                    let ra = _mm_unpacklo_epi8(bytes, _mm_setzero_si128());
                    _mm_storeu_si128(d.as_mut_ptr().cast(), _mm_unpacklo_epi16(bg, ra));
                    _mm_storeu_si128(d.as_mut_ptr().add(4).cast(), _mm_unpackhi_epi16(bg, ra));
                }
            }
            (tail, rest)
        };
        for (d, &v) in rest.iter_mut().zip(tail) {
            *d = gray(u32::from(v));
        }
    }
}

#[test]
fn gray_blit_matches_clipped_pixel_loop() {
    let (stride, height) = (23, 9);
    for w in [0, 1, 7, 8, 9, 15, 16, 17, 24, 33] {
        let src: Vec<_> = (0..w * 13).map(|i| (i * 73) as u8).collect();
        for left in [i32::MIN, -25, -3, 0, 1, 7, 22, 23, i32::MAX] {
            for top in [i32::MIN, -13, -3, 0, 3, 8, 9, i32::MAX] {
                let mut expected = vec![0xfeed_beef; stride * height];
                let mut actual = expected.clone();
                for j in 0..13 {
                    for i in 0..w {
                        let x = i64::from(left) + i as i64;
                        let y = i64::from(top) + j as i64;
                        if (0..stride as i64).contains(&x) && (0..height as i64).contains(&y) {
                            expected[y as usize * stride + x as usize] =
                                gray(src[j * w + i] as u32);
                        }
                    }
                }
                blit_gray(&mut actual, stride, &src, w, left, top);
                assert_eq!(actual, expected, "{w} {left} {top}");
            }
        }
    }
}

pub fn area() -> RECT {
    // SAFETY: SPI_GETWORKAREA writes exactly one RECT to the supplied pointer.
    unsafe {
        let mut a = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut a as *mut RECT).cast(), 0) == 0 {
            a.right = GetSystemMetrics(SM_CXSCREEN);
            a.bottom = GetSystemMetrics(SM_CYSCREEN);
        }
        a
    }
}
impl Canvas {
    #[cfg(test)]
    pub fn new(width: i32, height: i32) -> Self {
        Self::for_window(null_mut(), width, height).unwrap()
    }
    pub(super) fn fit(width: i32, height: i32, dpi: u32, work_width: i32, work_height: i32) -> f64 {
        let native = if dpi == 0 { 1. } else { dpi as f64 / 96. };
        if work_height <= 8 || work_width <= 0 {
            return native;
        }
        native
            .min((work_height - 8) as f64 / height.max(1) as f64)
            .min(work_width as f64 / width.max(1) as f64)
    }
    pub fn for_window(h: HWND, width: i32, height: i32) -> Result<Self> {
        // SAFETY: no HWND is dereferenced. MONITORINFO is sized and writable,
        // and missing windows use the system DPI and work area.
        unsafe {
            use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
            let mut mon = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let info = !h.is_null()
                && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mon) != 0;
            let a = if info { mon.rcWork } else { area() };
            let dpi = if info { GetDpiForWindow(h) } else { 0 };
            let dpi = if dpi == 0 { GetDpiForSystem() } else { dpi };
            Self::try_scaled(
                width,
                height,
                Self::fit(width, height, dpi, a.right - a.left, a.bottom - a.top),
            )
        }
    }
    #[cfg(test)]
    pub(super) fn scaled(width: i32, height: i32, scale: f64) -> Self {
        Self::try_scaled(width, height, scale).unwrap()
    }

    fn try_scaled(width: i32, height: i32, scale: f64) -> Result<Self> {
        ensure!(
            width > 0 && height > 0 && scale.is_finite() && scale > 0.,
            "Некорректный размер или масштаб окна"
        );
        let (width, height) = (
            ((width as f64 * scale).round() as i32).max(1),
            ((height as f64 * scale).round() as i32).max(1),
        );
        // GDI's image size is a DWORD in bytes. This also keeps every
        // pixel offset in i32 and each DIB slice below isize::MAX on x64.
        ensure!(
            width.checked_mul(height).is_some_and(|n| n <= i32::MAX / 2),
            "Слишком большой буфер окна"
        );
        // SAFETY: a top-down 32-bit DIB has exactly width pixels per row.
        // The memory DC and selected bitmap remain owned by this canvas, or
        // are both released here if setup fails.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            ensure!(
                !dc.is_null(),
                "Не удалось создать графический контекст окна"
            );
            let mut info = BITMAPINFO::default();
            let h = &mut info.bmiHeader;
            h.biSize = size_of::<BITMAPINFOHEADER>() as _;
            h.biWidth = width;
            h.biHeight = -height;
            h.biPlanes = 1;
            h.biBitCount = 32;
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                DeleteDC(dc);
                bail!("Не удалось выделить графический буфер окна {width} × {height}");
            }
            let prev = SelectObject(dc, bmp);
            if prev.is_null() {
                DeleteObject(bmp);
                DeleteDC(dc);
                bail!("Не удалось подключить графический буфер окна");
            }
            SetBkMode(dc, TRANSPARENT as _);
            Ok(Self {
                dc,
                bmp,
                prev,
                bits: bits.cast(),
                width,
                height,
                scale,
                labels: Default::default(),
                art_cache: Default::default(),
                fonts: HashMap::new(),
                #[cfg(all(feature = "terminal", test))]
                clipped: vec![],
                hot: String::new(),
                #[cfg(feature = "terminal")]
                accent: 255,
                #[cfg(feature = "terminal")]
                expanded_toast: false,
                hits: vec![],
            })
        }
    }
    fn z(&self, n: i32) -> i32 {
        (self.scale * n as f64).round() as i32
    }
    pub fn start(&mut self) {
        self.hits.clear();
        #[cfg(feature = "terminal")]
        {
            self.expanded_toast = false;
        }
        self.labels.begin_frame();
        #[cfg(all(feature = "terminal", test))]
        self.clipped.clear();
        // SAFETY: flush batched work before writing all pixels of the owned
        // 32-bit DIB. The length was checked in try_scaled.
        unsafe {
            GdiFlush();
            std::ptr::write_bytes(self.bits, 0, (self.width * self.height) as usize);
        }
    }
    pub fn slider(&self, x: i32, limit: u32) -> u32 {
        let width = (self.z(305) - self.z(163)).max(1);
        let dx = x.saturating_sub(self.z(163)).clamp(0, width) as u32;
        ((dx * (limit / 5) + width as u32 / 2) / width as u32) * 5
    }
    pub fn hit(&self, x: i32, y: i32) -> String {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, id)| id.clone())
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
        // SAFETY: GDI clips the supplied RECT against the selected DIB.
        // The stock brush is borrowed from Windows.
        unsafe {
            SetDCBrushColor(self.dc, ink(n));
            FillRect(self.dc, &self.bounds(x, y, a, b), GetStockObject(DC_BRUSH));
        }
    }
    pub fn text(
        &mut self,
        geometry: (i32, i32, i32, i32),
        t: &str,
        color: u32,
        mono: bool,
        bold: bool,
        align: u32,
    ) {
        let face = typography::Face::for_text(mono, bold);
        self.typeset(geometry, t, color, face, align);
    }
    pub fn t(&mut self, x: i32, y: i32, a: i32, size: i32, t: &str) {
        self.text((x, y, a, size), t, 255, true, false, 0)
    }
    pub fn label(&mut self, x: i32, y: i32, a: i32, size: i32, t: &str) {
        self.text((x, y, a, size), t, 249, false, false, 0)
    }
    pub fn button(&mut self, (x, y, a, b): (i32, i32, i32, i32), t: &str, id: &str, style: i32) {
        self.target(x, y, a, b, id);
        let hot = self.hot == id && !id.is_empty();
        #[cfg(feature = "terminal")]
        if self.accent > 255 && style == 2 && !t.is_empty() {
            self.link_text((x, y, a, b), t, id, 1);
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
            );
            self.button_text(
                self.bounds(x, y, a, b),
                t,
                if id.is_empty() { 204 } else { 255 },
            );
            return;
        }
        if hot {
            self.fill(x, y, a, b, 54)
        }
        let sz = 13;
        self.text(
            (x + 3, y + (b - sz - 6) / 2, a - 6, sz),
            t,
            if id.is_empty() { 204 } else { 255 },
            false,
            true,
            DT_CENTER,
        )
    }
    // Draw both controls with the same stroke width regardless of font substitution.
    pub fn window_button(&mut self, x: i32, y: i32, height: i32, id: &str) {
        self.button(
            (x, y, 40, height),
            "",
            if id == "back" { "close" } else { id },
            2,
        );
        let half = self.z(6).max(3);
        let cx = self.z(x + 20);
        let cy = self.z(y + height / 2);
        let r = self.scale as f32 * 0.85;
        // SAFETY: after the flush each pixel is clipped against both DIB
        // dimensions. The checked canvas area fits the i32 offset.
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
        // SAFETY: resource 1 is the executable's shared icon. LoadIconW
        // borrows it for the process lifetime, DrawIconEx uses our memory DC.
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
        let (w, h) = (self.z(width), self.z(width.saturating_mul(5) / 6));
        if w <= 0 || h <= 0 || w > self.width || h > self.height {
            return;
        }
        let key = (art.mask, w, h);
        let mut cache = self.art_cache.borrow_mut();
        if cache.as_ref().is_some_and(|c| c.key != key) {
            *cache = None;
        }
        let entry = cache.get_or_insert_with(|| ArtCache {
            key,
            frames: art.render(w as usize, h as usize),
        });
        let Some(f) = frame
            .checked_rem(entry.frames.len())
            .and_then(|i| entry.frames.get(i))
        else {
            return;
        };
        let (left, top) = (self.z(x), self.z(y));
        let stride = self.width as usize;
        // SAFETY: this is the only access to the DIB during blit_gray. The
        // source cache is separate and GDI work is flushed before the write.
        unsafe {
            GdiFlush();
            let pixels = std::slice::from_raw_parts_mut(self.bits, stride * self.height as usize);
            blit_gray(pixels, stride, f, w as usize, left, top);
        }
    }
    // Only the compact/full switch needs a resize. Keep the current monitor and origin.
    pub fn resize_at_current_position(&self, h: HWND) {
        // SAFETY: all output buffers are local, correctly sized structures.
        unsafe {
            let mut r = RECT::default();
            let mut mon = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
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
        // SAFETY: SetWindowPos consumes the coordinates and HWNDs by value.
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
        let dirty = dirty.map(|r| RECT {
            left: r.left.max(0),
            top: r.top.max(0),
            right: r.right.min(self.width),
            bottom: r.bottom.min(self.height),
        });
        if dirty.is_some_and(|r| r.right <= r.left || r.bottom <= r.top) {
            return;
        }
        self.encode(alpha, dirty);
        // SAFETY: all pointers in the layered-window descriptor are to live
        // stack values or this canvas's DC. Windows copies the pixels synchronously.
        unsafe {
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
    fn encode(&self, alpha: u32, dirty: Option<RECT>) {
        let alpha = alpha.min(255);
        // SAFETY: the DIB is owned by this UI thread. No GDI call occurs
        // during encoding and the row bounds are clipped before use.
        unsafe {
            GdiFlush();
            let bits =
                std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize);
            let mut area = dirty.unwrap_or(rect(0, 0, self.width, self.height));
            area.left = area.left.max(0);
            area.top = area.top.max(0);
            area.right = area.right.min(self.width);
            area.bottom = area.bottom.min(self.height);
            if area.left >= area.right || area.top >= area.bottom {
                return;
            }
            let border = gray(90) | ((alpha + (255 - alpha) * 90 / 255) << 24);
            for y in area.top..area.bottom {
                let offset = y * self.width;
                let Some(row) =
                    bits.get_mut((offset + area.left) as usize..(offset + area.right) as usize)
                else {
                    continue;
                };
                #[cfg(feature = "terminal")]
                let color = self.accent > 255;
                #[cfg(not(feature = "terminal"))]
                let color = false;
                if color {
                    if alpha == 255 {
                        for p in row.iter_mut() {
                            *p |= 0xff00_0000;
                        }
                    } else {
                        encode_color(row, alpha);
                    }
                } else {
                    for p in row.iter_mut() {
                        let v = *p & 255;
                        *p = gray(v) | ((alpha + (255 - alpha) * v / 255) << 24);
                    }
                }
                if y == 0 || y == self.height - 1 {
                    row.fill(border);
                } else {
                    if area.left == 0 {
                        if let Some(first) = row.first_mut() {
                            *first = border;
                        }
                    }
                    if area.right == self.width {
                        if let Some(last) = row.last_mut() {
                            *last = border;
                        }
                    }
                }
            }
            self.labels.protect_contrast(bits, self.width, area, alpha);
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: release the owning memory DC before its bitmap and fonts.
        // Even a failed font restore cannot leave an object selected on teardown.
        unsafe {
            SelectObject(self.dc, self.prev);
            DeleteDC(self.dc);
            for &font in self.fonts.values() {
                DeleteObject(font);
            }
            DeleteObject(self.bmp);
        }
    }
}
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: HWND, key: u32, value: *const i32, size: u32) -> i32;
    fn DwmExtendFrameIntoClientArea(h: HWND, margins: *const [i32; 4]) -> i32;
}
// Keep both modes rectangular on Windows 11. Older DWM versions ignore this attribute.
pub(super) unsafe fn own_window_corners(h: HWND) {
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_DONOTROUND: i32 = 1;
    DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND, 4);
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
        DispatcherQueueOptions, RoInitialize, RoUninitialize, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
        RO_INIT_SINGLETHREADED,
    },
    UI::Composition::{Compositor, Desktop::DesktopWindowTarget, SpriteVisual},
};

#[path = "blur.rs"]
mod blur;

// The dispatcher belongs to the UI thread, not to whichever HWND was the
// first to need blur. A toast can be replaced while the main window is live.
pub(crate) struct UiComposition {
    queue: std::cell::OnceCell<Option<windows::System::DispatcherQueueController>>,
    com: bool,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl UiComposition {
    pub(crate) fn new() -> Self {
        // SAFETY: this !Send owner pairs successful initialization with
        // RoUninitialize on the same thread.
        let com = unsafe { RoInitialize(RO_INIT_SINGLETHREADED).is_ok() };
        Self {
            queue: Default::default(),
            com,
            _thread: Default::default(),
        }
    }

    fn ready(&self) -> Result<()> {
        ensure!(self.com, "COM недоступен для интерфейса");
        if self.queue.get().is_none() {
            let queue = if windows::System::DispatcherQueue::GetForCurrentThread().is_ok() {
                None
            } else {
                // SAFETY: ready() first checks COM initialization and creates
                // at most one dispatcher on this STA thread.
                Some(unsafe {
                    CreateDispatcherQueueController(DispatcherQueueOptions {
                        dwSize: size_of::<DispatcherQueueOptions>() as u32,
                        threadType: DQTYPE_THREAD_CURRENT,
                        apartmentType: DQTAT_COM_STA,
                    })?
                })
            };
            let _ = self.queue.set(queue);
        }
        Ok(())
    }
}
impl Drop for UiComposition {
    fn drop(&mut self) {
        // SAFETY: pump messages on this queue's owning thread until WinRT
        // finishes shutdown. No MSG is read unless PeekMessageW succeeds.
        unsafe {
            if let Some(Some(queue)) = self.queue.take() {
                if let Ok(done) = queue.ShutdownQueueAsync() {
                    // This is a current-thread dispatcher. Blocking on GetResults
                    // would prevent it from processing its own shutdown.
                    let mut msg = MSG::default();
                    while done.Status().is_ok_and(|s| s.0 == 0) {
                        if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        } else {
                            MsgWaitForMultipleObjectsEx(
                                0,
                                null(),
                                10,
                                QS_ALLINPUT,
                                MWMO_INPUTAVAILABLE,
                            );
                        }
                    }
                    let _ = done.GetResults();
                }
            }
            if self.com {
                RoUninitialize();
            }
        }
    }
}
const HOST_BACKDROP: u32 = 17;

unsafe fn restore_layered_parent(h: HWND) {
    DwmExtendFrameIntoClientArea(h, &[0; 4]);
    DwmSetWindowAttribute(h, HOST_BACKDROP, &0, 4);
    layered(h, true);
}

struct Backdrop {
    host: windows::UI::Composition::CompositionBackdropBrush,
    effect: Option<windows::UI::Composition::CompositionEffectBrush>,
    child: HWND,
    visual: SpriteVisual,
    _target: DesktopWindowTarget,
    _compositor: Compositor,
}
impl Drop for Backdrop {
    fn drop(&mut self) {
        let _ = self
            ._target
            .SetRoot(None::<&windows::UI::Composition::Visual>);
        let _ = self._target.Close();
        let _ = self._compositor.Close();
    }
}
impl Backdrop {
    unsafe fn attach(ui: &UiComposition, h: HWND) -> Result<Self> {
        ui.ready()?;
        windows::core::HRESULT(DwmSetWindowAttribute(h, HOST_BACKDROP, &1, 4)).ok()?;
        // Compositor::new() caches its activation factory process-wide. On
        // Windows a subsequent UI thread can fault inside ActivateInstance
        // after the first STA exits. Activate against the current STA.
        let comp: Compositor = windows::Win32::System::WinRT::RoActivateInstance(
            &<Compositor as windows_core::RuntimeName>::NAME.into(),
        )?
        .cast()?;
        let interop: ICompositorDesktopInterop = comp.cast()?;
        layered(h, false);
        windows::core::HRESULT(DwmExtendFrameIntoClientArea(h, &[-1; 4])).ok()?;
        // Attaching the backdrop can leave the previous bitmap in
        // the redirected parent. Clear that alpha before attaching the child.
        let mut r = RECT::default();
        ensure!(
            GetClientRect(h, &mut r) != 0,
            "не удалось определить размер окна"
        );
        let dc = GetDC(h);
        ensure!(!dc.is_null(), "нет контекста окна");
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
            host,
            child,
            effect,
            visual,
            _target: target,
            _compositor: comp,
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
    // Drop the native child and DWM resources only on an explicit switch
    // to black. A temporary zero on the blur slider keeps its warm target.
    pub fn release_on_black(&mut self, h: HWND) {
        if let Some(b) = self.backdrop.take() {
            let child = b.child;
            drop(b);
            // SAFETY: check the owning HWND before destroying its child.
            // All native resources are released on the creating thread.
            unsafe {
                if GetParent(child) == h {
                    DestroyWindow(child);
                }
                restore_layered_parent(h);
            }
        }
        self.last = None;
        self.failed = false;
    }

    // Zero opacity hides the visual but does not restore WS_EX_LAYERED on its parent.
    pub fn has_backdrop(&self) -> bool {
        self.backdrop.is_some()
    }
    pub fn available(&self) -> bool {
        !self.failed
    }
    pub fn target(&mut self, ui: &UiComposition, h: HWND, strength: usize, fade: u8) -> HWND {
        if self.last != Some((strength, fade)) {
            if strength > 0 && self.backdrop.is_none() && !self.failed {
                // SAFETY: h is a UI window this dispatcher owns. The call
                // uses the current thread's COM apartment and window class.
                match unsafe { Backdrop::attach(ui, h) } {
                    Ok(layer) => self.backdrop = Some(layer),
                    // SAFETY: restore the same HWND if setup failed midway.
                    Err(_) => unsafe {
                        restore_layered_parent(h);
                        self.failed = true;
                    },
                }
            }
            if let Some(b) = &mut self.backdrop {
                // HostBackdrop is already blurred. Fade it in only at low strengths.
                if let Some(effect) = &b.effect {
                    if self.last.map(|v| v.0) != Some(strength)
                        && blur::apply(effect, strength).is_err()
                    {
                        // Keep the entire slider useful on systems without Gaussian blur.
                        b.effect = None;
                        if b.visual.SetBrush(&b.host).is_err() {
                            self.failed = true;
                        }
                    }
                }
                let limit = if b.effect.is_some() { 30. } else { 100. };
                let amount = (strength as f32 / limit).min(1.) * (fade as f32 / 255.);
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
    #[cfg(feature = "terminal")]
    pub(super) unsafe fn save_native_menu(&self, h: HWND, name: &str) {
        // WM_PRINT on a test-owned window. No screen pixels are read.
        SendMessageW(
            h,
            WM_PRINT,
            self.dc as usize,
            (PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND) as isize,
        );
        self.terminal_capture(name);
    }
    pub fn pixels(&self) -> Vec<u8> {
        // SAFETY: the test copies the entire checked, flushed DIB.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize)
                .iter()
                .map(|p| *p as u8)
                .collect()
        }
    }
    pub fn capture_strip(&mut self, src: HDC, y: i32) {
        // SAFETY: the display test provides its live source DC and releases
        // it only after this synchronous copy to the canvas.
        unsafe {
            BitBlt(self.dc, 0, y, 320, 100, src, 200, 260, SRCCOPY);
        }
    }
    pub fn snap(&self, name: &str) {
        // SAFETY: flush this test thread's pending drawing before reading
        // the contiguous DIB. The canvas remains alive through PNG encoding.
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
