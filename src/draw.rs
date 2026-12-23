use super::*;
use std::collections::HashMap;
use windows_sys::Win32::Graphics::Gdi::*;
pub struct Art {
    frames: Vec<Vec<u8>>,
    ends: Vec<u128>,
}
impl Art {
    pub fn load() -> Self {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut reader = options
            .read_info(&include_bytes!("../assets/animation.gif")[..])
            .unwrap();
        let (w, h) = (reader.width() as usize, reader.height() as usize);
        let mut src = vec![0u8; w * h];
        let mut frames = vec![];
        let mut ends = vec![];
        let mut total = 0u128;
        while let Some(f) = reader.read_next_frame().unwrap() {
            total += if f.delay == 0 {
                100
            } else {
                u128::from(f.delay) * 10
            };
            ends.push(total);
            for (i, c) in f.buffer.chunks_exact(4).enumerate() {
                let x = f.left as usize + i % f.width as usize;
                let y = f.top as usize + i / f.width as usize;
                if c[3] != 0 && x >= 48 {
                    src[y * w + x] = 255 - c[2]
                }
            }
            for (a, b, r, k) in [(211, 176, 6, 0.60), (106, 88, 4, 0.87)] {
                let mut out = vec![0u8; a * b];
                for y in 0..b {
                    for x in 0..a {
                        let (mut peak, mut sum, mut count) = (0, 0, 0);
                        for j in y * h / b..(y + 1) * h / b {
                            for i in x * w / a..(x + 1) * w / a {
                                let v = src[j * w + i];
                                peak = peak.max(v);
                                sum += v as usize;
                                count += 1
                            }
                        }
                        out[y * a + x] = (k * peak as f64 + 1.4 * sum as f64 / count as f64) as u8;
                    }
                }
                for y in 0..b {
                    for x in 0..a {
                        if out[y * a + x] == 0 {
                            continue;
                        }
                        let mut n = 0;
                        'rows: for j in y.saturating_sub(r)..=(y + r).min(b - 1) {
                            for i in x.saturating_sub(r)..=(x + r).min(a - 1) {
                                if out[j * a + i] > 0 {
                                    n += 1;
                                    if n >= 4 {
                                        break 'rows;
                                    }
                                }
                            }
                        }
                        if n < 4 {
                            out[y * a + x] = 0
                        }
                    }
                }
                frames.push(out)
            }
            if f.dispose == gif::DisposalMethod::Background {
                src.fill(0)
            }
        }
        Self { frames, ends }
    }
    // Frame selection must not depend on paint events or Windows timer frequency.
    pub fn frame(&self, elapsed: Duration) -> usize {
        let t = elapsed.as_millis() % self.ends.last().unwrap();
        self.ends.partition_point(|end| *end <= t)
    }
}
pub struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
    scale: f64,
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
            let (width, height) = (
                (width as f64 * scale) as i32,
                (height as f64 * scale) as i32,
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
    pub fn target(&mut self, x: i32, y: i32, a: i32, b: i32, id: &str) {
        self.hits
            .push((rect(self.z(x), self.z(y), self.z(a), self.z(b)), id.into()))
    }
    pub fn fill(&self, x: i32, y: i32, a: i32, b: i32, n: u32) {
        unsafe {
            let brush = CreateSolidBrush(gray(n));
            FillRect(
                self.dc,
                &rect(self.z(x), self.z(y), self.z(a), self.z(b).max(1)),
                brush,
            );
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
    pub fn girl(&self, art: &Art, x: i32, y: i32, frame: usize, small: bool, width: i32) {
        unsafe {
            GdiFlush();
            let (a, b) = if small { (106, 88) } else { (211, 176) };
            let f = &art.frames[2 * frame + small as usize];
            let (ww, hh) = (self.z(width), self.z(width * b / a));
            for j in 0..hh {
                for i in 0..ww {
                    let dst = (self.z(y) + j) * self.width + self.z(x) + i;
                    if dst >= 0 && dst < self.width * self.height {
                        *self.bits.add(dst as usize) =
                            gray(f[((j * b / hh) * a + i * a / ww) as usize] as u32)
                    }
                }
            }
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
        unsafe {
            GdiFlush();

            let bits =
                std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize);
            for (i, p) in bits.iter_mut().enumerate() {
                let x = i % self.width as usize;
                let v = if x == 0
                    || x + 1 == self.width as usize
                    || i < self.width as usize
                    || i >= ((self.height - 1) * self.width) as usize
                {
                    90
                } else {
                    *p & 255
                };
                *p = gray(v) | ((alpha + (255 - alpha) * v / 255) << 24)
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

include!("custom.rs");

include!("starfield.rs");
