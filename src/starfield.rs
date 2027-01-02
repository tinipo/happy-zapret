// Five-bit rows of an ASCII bitmap font. The tiny glyphs stay sharp at notification size.
fn glyph(ch: u8) -> [u8; 7] {
    match ch {
        b'.' => [0, 0, 0, 4, 0, 0, 0],
        b':' => [0, 4, 0, 0, 0, 4, 0],
        b'-' => [0, 0, 0, 31, 0, 0, 0],
        b'|' => [4; 7],
        b'+' => [0, 4, 4, 31, 4, 4, 0],
        b'*' => [0, 21, 14, 31, 14, 21, 0],
        b'#' => [0, 10, 31, 10, 31, 10, 0],
        b'@' => [14, 17, 23, 21, 23, 16, 14],
        _ => [0; 7],
    }
}
const STARS: &str = include_str!("../assets/stars.txt");
impl Canvas {
    pub fn starfield(&self, x: i32, y: i32, width: i32, t: f64) {
        // Keep the projection clipped to the art slot, independent of the window DPI.
        let (x, y, w, h) = (
            self.z(x),
            self.z(y),
            self.z(width),
            self.z(width.saturating_mul(5) / 6),
        );
        if w <= 0 || h <= 0 || w > self.width || h > self.height {
            return;
        }
        let scale = w as f64 / 211.;
        let mut lines = STARS.lines();
        let cells: [&[u8]; 23] =
            std::array::from_fn(|_| lines.next().unwrap_or_default().as_bytes());
        let (flare, rest) = cells.split_at(13);
        let (spark, glint) = rest.split_at(7);
        let mut seed = 74191u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as f64 / 4294967296.
        };
        // SAFETY: finish pending GDI operations on this UI thread before
        // drawing the star pixels directly into the DIB.
        unsafe {
            GdiFlush();
        }
        let put = |px: i32, py: i32, ch: u8, light: u32, sz: f64| {
            let rows = glyph(ch);
            let unit = (scale * sz).max(0.45);
            for (j, row) in rows.iter().enumerate() {
                if *row == 0 {
                    continue;
                }
                for i in 0..5 {
                    if row & (16 >> i) == 0 {
                        continue;
                    }
                    let dx = px + ((i - 2) as f64 * unit).round() as i32;
                    let dy = py + ((j as i32 - 3) as f64 * unit).round() as i32;
                    for v in 0..unit.round().max(1.) as i32 {
                        for u in 0..unit.round().max(1.) as i32 {
                            let (a, b) = (dx + u, dy + v);
                            let (sx, sy) = (x.saturating_add(a), y.saturating_add(b));
                            if (0..w).contains(&a)
                                && (0..h).contains(&b)
                                && (0..self.width).contains(&sx)
                                && (0..self.height).contains(&sy)
                            {
                                // SAFETY: both coordinates are clipped to the
                                // canvas and try_scaled checked width * height.
                                unsafe {
                                    let p = self.bits.add((sy * self.width + sx) as usize);
                                    *p = (*p).max(gray(light));
                                }
                            }
                        }
                    }
                }
            }
        };
        // Each star moves in depth on its own cycle. Opposite phases overlap continuously.
        for _ in 0..92 {
            let a = random() * std::f64::consts::TAU;
            let phase = random() * std::f64::consts::TAU;
            let z = 1.6 + 0.97 * (phase + t * (0.62 + random() * 0.5)).cos();
            let r = (0.12 + random() * 0.9) / z;
            let dx = 0.5 + a.cos() * r;
            let dy = 0.5 + a.sin() * r;
            let light = (36. + 108. / z) as u32;
            put(
                (dx * w as f64) as i32,
                (dy * h as f64) as i32,
                if z < 0.92 {
                    b'+'
                } else if z < 1.3 {
                    b':'
                } else {
                    b'.'
                },
                light,
                0.82,
            )
        }
        // Large four-point stars resolve into individual characters as they approach.
        for (i, (dx, dy, phase)) in [
            (0.235, 0.167, 0.),
            (-0.253, -0.214, 2.1),
            (0.255, -0.235, 4.2),
            (-0.25, 0.229, 5.25),
            (-0.04, -0.025, std::f64::consts::PI),
        ]
        .into_iter()
        .enumerate()
        {
            let angle = t * (0.87 + i as f64 * 0.042) + phase;
            let depth = 0.5 + 0.5 * angle.cos();
            let proj = 1. / (1.95 - depth * 1.12);
            let cx = ((0.5 + dx * 0.88 * proj + 0.022 * angle.sin()) * w as f64) as i32;
            let cy = ((0.5 + dy * 0.70 * proj + 0.022 * angle.cos()) * h as f64) as i32;
            let size = 0.64 + 0.43 * depth;
            let margin = |len: i32, extent: f64| {
                ((extent * scale * size).ceil() as i32 + 2).min((len - 1) / 2)
            };
            let rx = margin(w, 39.);
            let ry = margin(h, 46.);
            let cx = cx.clamp(rx, w - 1 - rx);
            let cy = cy.clamp(ry, h - 1 - ry);
            let near = ((depth - 0.58) / 0.28).clamp(0., 1.);
            let far = ((0.45 - depth) / 0.32).clamp(0., 1.);
            for (sprite, opacity) in [(glint, far), (spark, 1. - far - near), (flare, near)] {
                if opacity <= 0. {
                    continue;
                }
                let mid = sprite.len() as i32 / 2;
                for (j, line) in sprite.iter().enumerate() {
                    for (k, ch) in line.iter().enumerate() {
                        if *ch == b' ' {
                            continue;
                        }
                        let u = k as i32 - mid;
                        let v = j as i32 - mid;
                        let light = (opacity
                            * (130. + 125. * depth)
                            * (1. - 0.045 * (u.abs() + v.abs()) as f64))
                            as u32;
                        put(
                            cx + (u as f64 * 6. * scale * size).round() as i32,
                            cy + (v as f64 * 7. * scale * size).round() as i32,
                            *ch,
                            light,
                            size,
                        )
                    }
                }
            }
        }
    }
}

#[test]
fn starfield_preview() {
    let mut c = Canvas::new(211, 176);
    let mut previous = Vec::new();
    for i in 0..80 {
        c.start();
        c.starfield(0, 0, 211, i as f64 / 10.);
        let frame: Vec<u8> = c.pixels().into_iter().map(|p| p.max(17)).collect();
        assert_ne!(previous, frame);
        assert!(frame.iter().filter(|x| **x > 100).count() > 60);
        previous = frame;
    }
}

#[cfg(test)]
impl Canvas {
    pub fn inside(&self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        // SAFETY: flush batched drawing first and hold a read-only view for
        // this check. No concurrent access to the UI thread's DIB.
        let px = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize)
        };
        let (l, t, r, b) = (self.z(left), self.z(top), self.z(right), self.z(bottom));
        px.iter().enumerate().all(|(i, v)| {
            *v == 0
                || ((l..r).contains(&(i as i32 % self.width))
                    && (t..b).contains(&(i as i32 / self.width)))
        }) && px.iter().any(|v| *v != 0)
    }
}
