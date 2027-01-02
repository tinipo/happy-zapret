#[cfg(test)]
impl Canvas {
    pub fn terminal_capture(&self, name: &str) {
        // SAFETY: this test does not repaint the DIB during the read.
        // GdiFlush completes the final queued drawing operation first.
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize)
        };
        let mut data = Vec::new();
        for p in pixels {
            let rgb = [
                ((*p >> 16) & 255) as u8,
                ((*p >> 8) & 255) as u8,
                (*p & 255) as u8,
            ];
            let base = (255 - *rgb.iter().max().unwrap() as u32) * 19 / 255;
            for ch in rgb {
                data.push((ch as u32 + base) as u8)
            }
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
#[cfg(test)]
#[test]
fn terminal_ink_test() {
    fs::create_dir_all("target").unwrap();
    let mut c = Canvas::scaled(826, 350, 1.);
    c.start();
    for i in 0..8 {
        c.girl(
            &Art::load(),
            (i % 4) as i32 * 206 + 6,
            (i / 4) as i32 * 172 + 4,
            i,
            196,
        )
    }
    c.terminal_capture("terminal-poses");
    let p = c.pixels();
    let bright = p.iter().filter(|&&v| v > 190).count();
    let soft = p.iter().filter(|&&v| v > 0 && v < 60).count();
    println!("bright {bright} soft {soft}");
    assert!(bright > 800);
}

// Original Saitamaar ink samples are in a fixed 600 × 500 coordinate system.
// Integrate the footprint of each non-empty source pixel once in device pixels.
// A global translation centres all eight poses without tracking the head between frames.
fn crisp_frame(points: &[(usize, usize, f32)], w: usize, h: usize) -> Vec<u8> {
    let sx = w as f32 / 600.;
    let sy = h as f32 / 500.;
    let mut dst = vec![0f32; w * h];
    for &(x, y, alpha) in points {
        let left = (x + 37) as f32 * sx;
        let top = (y + 4) as f32 * sy;
        let right = left + sx;
        let bottom = top + sy;
        for j in top as usize..(bottom.ceil() as usize).min(h) {
            let dy = bottom.min((j + 1) as f32) - top.max(j as f32);
            for i in left as usize..(right.ceil() as usize).min(w) {
                let dx = right.min((i + 1) as f32) - left.max(i as f32);
                if let Some(pixel) = dst.get_mut(j * w + i) {
                    *pixel += alpha * dx * dy;
                }
            }
        }
    }
    // At small scales an original one-pixel stroke may cover less than a quarter
    // of a pixel. Normalize by its projected width, without dilating the glyph.
    let stroke = sx.min(sy).clamp(0.13, 1.);
    dst.into_iter()
        .map(|a| ((a / stroke - 24.) * 1.66).round() as u8)
        .collect()
}
pub const WHITE: u32 = 0x1ffffff;
impl Canvas {
    pub fn hover(&self) -> u32 {
        if self.accent == WHITE {
            195
        } else {
            self.accent
        }
    }
    pub fn link_text(&mut self, (x, y, w, h): (i32, i32, i32, i32), t: &str, id: &str, align: u32) {
        let color = if id.is_empty() {
            128
        } else if self.hot == id {
            self.hover()
        } else {
            247
        };
        self.text(
            (x + 2, y + (h - 20) / 2, w - 4, 14),
            t,
            color,
            true,
            false,
            align,
        );
    }
    pub fn link(&mut self, x: i32, y: i32, w: i32, h: i32, t: &str, id: &str) {
        self.target(x, y, w, h, id);
        self.link_text((x, y, w, h), t, id, 1);
    }
    pub fn primary(&mut self, x: i32, y: i32, w: i32, h: i32, t: &str, id: &str) {
        // A busy action is a status label. Keep the same dark surface and
        // light type as the other unavailable buttons, with no hover state.
        if id.is_empty() {
            self.button((x, y, w, h), t, "", 0);
            return;
        }
        self.target(x, y, w, h, id);
        let bg = if self.hot == id {
            self.hover_fill()
        } else {
            self.accent
        };
        self.fill(x, y, w, h, bg);
        self.button_text(self.bounds(x, y, w, h), t, 16);
    }
    fn hover_fill(&self) -> u32 {
        if self.accent == WHITE {
            217
        } else {
            WHITE
        }
    }
    // Reuse the starfield's tiny ASCII alphabet so even a short spark
    // has the same baseline on fractional DPI and never selects a font.
    pub(super) fn spark(&self, x: i32, y: i32, ch: u8, ink: u32) {
        let rows = match ch {
            b'>' => [24, 12, 6, 3, 6, 12, 24],
            b'<' => [3, 6, 12, 24, 12, 6, 3],
            b'=' => [0, 0, 31, 0, 31, 0, 0],
            _ => glyph(ch),
        };
        for (dy, mut row) in rows.into_iter().enumerate() {
            while row != 0 {
                let bit = row.trailing_zeros() as i32;
                let len = (row >> bit).trailing_ones() as i32;
                self.fill(x + 3 - bit - len, y + dy as i32 - 3, len, 1, ink);
                row &= !(((1 << len) - 1) << bit);
            }
        }
    }
    pub fn rule(&self, x: i32, y: i32, w: i32) {
        self.fill(x, y, w, 1, 77);
        for at in [x, x + w] {
            self.fill(at - 4, y, 9, 1, 223);
            self.fill(at, y - 4, 1, 9, 223);
        }
    }
    pub fn sky(&self, area: (i32, i32, i32, i32), frame: usize) {
        const SOURCE: &str = include_str!("../assets/terminal-stars.txt");
        static ROWS: LazyLock<Vec<&[u8]>> =
            LazyLock::new(|| SOURCE.lines().map(str::as_bytes).collect());
        let (x, y, w, h) = area;
        let r = self.bounds(x, y, w, h);
        let scale = ((r.right - r.left) as f32 / 385.).min((r.bottom - r.top) as f32 / 161.);
        let ox = r.left + ((r.right - r.left) - (385. * scale).round() as i32) / 2;
        let oy = r.top + ((r.bottom - r.top) - (161. * scale).round() as i32) / 2;
        // Recreate a complete still from the 77 × 23 character grid. No sprites move.
        let offset = (frame % 96) * 23;
        // SAFETY: this thread owns the selected DIB and has exclusive access
        // to its pixels until the loop ends. No GDI calls occur during the loop.
        let bits = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize)
        };
        for (j, line) in ROWS.iter().skip(offset).take(23).enumerate() {
            for (i, &ch) in line.iter().enumerate() {
                if ch == b' ' {
                    continue;
                }
                let rows = if ch == b'%' {
                    [25, 26, 2, 4, 8, 11, 19]
                } else {
                    glyph(ch)
                };
                for (v, b) in rows.iter().enumerate() {
                    if *b == 0 {
                        continue;
                    }
                    for u in 0..5 {
                        if b & (16 >> u) == 0 {
                            continue;
                        }
                        let px = ox + (((5 * i + u) as f32 + 0.5) * scale) as i32;
                        let py = oy + (((7 * j + v) as f32 + 0.5) * scale) as i32;
                        let side = scale.round().max(1.) as i32;
                        for b in py..(py + side).min(r.bottom).min(self.height) {
                            for a in px..(px + side).min(r.right).min(self.width) {
                                if a >= 0 && b >= 0 {
                                    if let Some(pixel) = bits.get_mut((b * self.width + a) as usize)
                                    {
                                        *pixel = 0xffffff;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
