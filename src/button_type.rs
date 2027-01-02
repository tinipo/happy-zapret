//! Grayscale button type on translucent, per-pixel-alpha windows.
//! Render the mask once at high resolution, then blend it over the actual
//! surface. The desktop never participates in glyph rasterization.
use super::*;
use std::collections::VecDeque;

struct Label {
    text: String,
    limit: i32,
    width: usize,
    height: usize,
    #[cfg(all(feature = "terminal", test))]
    extent: i32,
    coverage: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Cache {
    masks: VecDeque<Label>,
    bytes: usize,
    contrast: Vec<(RECT, u32)>,
}

impl Cache {
    pub(super) fn begin_frame(&mut self) {
        self.contrast.clear();
    }

    // The alpha encoder ordinarily makes dark ink transparent. Keep the
    // button rectangle readable over pale backgrounds even at 95% transparency.
    fn remember(&mut self, r: RECT, ink: u32) {
        let floor = if ink < 128 { 237 } else { 173 };
        // A partial redraw can replace a label without starting a new frame.
        if let Some(entry) = self
            .contrast
            .iter_mut()
            .find(|(b, _)| b.top == r.top && b.left == r.left)
        {
            *entry = (r, floor);
        } else {
            self.contrast.push((r, floor));
        }
    }

    pub(super) fn protect_contrast(&self, pixels: &mut [u32], width: i32, dirty: RECT, alpha: u32) {
        if alpha >= 237 {
            return;
        }
        for &(r, floor) in &self.contrast {
            let left = r.left.max(dirty.left);
            let right = r.right.min(dirty.right);
            if alpha >= floor || left >= right {
                continue;
            }
            for y in r.top.max(dirty.top)..r.bottom.min(dirty.bottom) {
                let offset = y * width;
                let Some(row) = pixels.get_mut((offset + left) as usize..(offset + right) as usize)
                else {
                    continue;
                };
                for p in row {
                    *p = (*p & 0x00ff_ffff) | ((*p >> 24).max(floor) << 24);
                }
            }
        }
    }
}

impl Label {
    fn new(text: &str, limit: i32, size: i32) -> Option<Self> {
        let factor = if size < 24 { 3 } else { 2 };
        let height = (size.checked_mul(3)? / 2).max(1);
        let mut layer = Canvas::try_scaled(limit, height, factor as f64).ok()?;
        layer.start();
        layer.text((0, 0, limit, size), text, 255, false, true, DT_CENTER);
        let stride = layer.width as usize;
        // SAFETY: layer owns the entire checked, contiguous DIB. The flush
        // finishes its only outstanding operation before taking a read view.
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(layer.bits, stride * layer.height as usize)
        };
        let factor = factor as usize;
        let mut coverage = Vec::with_capacity((limit * height) as usize);
        let mut first = height as usize;
        let mut last = 0;
        for (y, lines) in pixels.chunks_exact(stride * factor).enumerate() {
            for x in 0..limit as usize {
                let mut sum = 0;
                for line in lines.chunks_exact(stride) {
                    for v in line.get(x * factor..(x + 1) * factor)? {
                        sum += (v & 255) as usize;
                    }
                }
                let v = (sum + factor * factor / 2) / (factor * factor);
                if v > 0 {
                    first = first.min(y);
                    last = y + 1;
                }
                coverage.push(v as u8);
            }
        }
        let width = limit as usize;
        first = first.min(last);
        let coverage = coverage.get(first * width..last * width)?.to_vec();
        Some(Self {
            text: text.into(),
            limit,
            width,
            height: last - first,
            coverage,
            #[cfg(all(feature = "terminal", test))]
            extent: layer.clipped.first().map_or(0, |row| row.1 / factor as i32),
        })
    }
}

impl Canvas {
    pub(super) fn button_text(&mut self, r: RECT, t: &str, color: u32) {
        self.labels.remember(r, color);
        if t.is_empty() {
            return;
        }
        let size = self.z(15).max(1);
        let limit = (r.right - r.left - self.z(8)).max(1);
        let cache = &mut self.labels;
        let label =
            if let Some(label) = cache.masks.iter().find(|v| v.limit == limit && v.text == t) {
                label
            } else {
                let Some(item) = Label::new(t, limit, size) else {
                    // A failed temporary DIB must not disable the parent button.
                    let mut text = w(caption(t));
                    let mut bounds = r;
                    // SAFETY: draw directly into the live parent DC using its current
                    // font and a NUL-terminated string valid through the call.
                    unsafe {
                        SetTextColor(self.dc, ink(color));
                        DrawTextW(
                            self.dc,
                            text.as_mut_ptr(),
                            -1,
                            &mut bounds,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                    }
                    return;
                };
                while cache.masks.len() >= 48 || cache.bytes + item.coverage.len() > 512 * 1024 {
                    let Some(old) = cache.masks.pop_front() else {
                        break;
                    };
                    cache.bytes -= old.coverage.len();
                }
                cache.bytes += item.coverage.len();
                cache.masks.push_back(item);
                let Some(item) = cache.masks.back() else {
                    return;
                };
                item
            };
        #[cfg(all(feature = "terminal", test))]
        if label.extent > limit {
            self.clipped.push((t.into(), label.extent, limit));
        }
        let left = (r.left + r.right - label.width as i32) / 2;
        let top = (r.top + r.bottom - label.height as i32) / 2;
        let stride = self.width as usize;
        // SAFETY: this method holds exclusive access to the canvas. GDI
        // completes all writes before we blend the mask into its checked DIB.
        let bits = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, stride * self.height as usize)
        };
        for (i, row) in label.coverage.chunks_exact(label.width).enumerate() {
            let y = top + i as i32;
            if y < r.top.max(0) || y >= r.bottom.min(self.height) {
                continue;
            }
            for (j, &a) in row.iter().enumerate() {
                let x = left + j as i32;
                if a == 0 || !(0..self.width).contains(&x) {
                    continue;
                }
                let Some(p) = bits.get_mut(y as usize * stride + x as usize) else {
                    continue;
                };
                let a = a as u32;
                let mix = |n: u32| (((*p >> n) & 255) * (255 - a) + color * a + 127) / 255;
                *p = (mix(16) << 16) | (mix(8) << 8) | mix(0);
            }
        }
    }
}
