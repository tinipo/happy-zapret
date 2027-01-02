pub struct Art {
    mask: bool,
}
struct ArtCache {
    key: (bool, i32, i32),
    frames: Vec<Vec<u8>>,
}
impl Art {
    pub fn load() -> Self {
        Self { mask: false }
    }
    pub fn mask() -> Self {
        Self { mask: true }
    }
    fn render(&self, w: usize, h: usize) -> Vec<Vec<u8>> {
        if self.mask {
            return Self::mask_frames(w, h);
        }
        // Saitamaar, 16 px. Each line stores a code point, advance and packed ink samples.
        let mut glyphs = HashMap::new();
        for row in include_str!("../assets/glyphs.txt").lines() {
            let mut numbers = row.split_whitespace();
            let Some(ch) = numbers
                .next()
                .and_then(|v| v.parse().ok())
                .and_then(char::from_u32)
            else {
                continue;
            };
            let Some(step) = numbers.next().and_then(|v| v.parse::<u16>().ok()) else {
                continue;
            };
            let dots = numbers
                .filter_map(|v| v.parse::<u32>().ok())
                .collect::<Vec<_>>();
            glyphs.insert(ch, (usize::from(step), dots));
        }
        let mut frames = vec![];
        for frame in include_str!("../assets/pursuer.txt").split('\x0c') {
            let mut points = vec![];
            for (j, line) in frame.lines().enumerate() {
                let mut x = 0usize;
                for ch in line.chars() {
                    let Some((step, dots)) = glyphs.get(&ch) else {
                        continue;
                    };
                    for d in dots {
                        let p = (d >> 8) as usize;
                        points.push((
                            (x + p % 20).saturating_sub(2),
                            18 * j + p / 20,
                            (d & 255) as f32,
                        ));
                    }
                    x += step;
                }
            }
            #[cfg(feature = "terminal")]
            frames.push(crisp_frame(&points, w, h));
            #[cfg(not(feature = "terminal"))]
            frames.push(resample(&points, w, h));
        }
        frames
    }
    fn mask_frames(w: usize, h: usize) -> Vec<Vec<u8>> {
        let mut points = vec![];
        for (y, l) in include_str!("../assets/mask.txt")
            .trim_start_matches('\u{feff}')
            .lines()
            .enumerate()
        {
            for (x, c) in l.chars().enumerate() {
                let Some(bits) = (c as u32).checked_sub(0x2800).filter(|v| *v <= 0xff) else {
                    continue;
                };
                for (i, b) in [0, 1, 2, 6, 3, 4, 5, 7].into_iter().enumerate() {
                    if bits & (1 << b) == 0 {
                        continue;
                    }
                    for u in 0..2 {
                        for v in 0..2 {
                            points.push((
                                25 + 9 * x + i / 4 * 4 + u,
                                6 + 18 * y + i % 4 * 4 + v,
                                248.,
                            ));
                        }
                    }
                }
            }
        }
        vec![resample(&points, w, h)]
    }
    pub fn frame(&self, elapsed: Duration) -> usize {
        if self.mask {
            0
        } else {
            (elapsed.as_millis() / 100 % 8) as usize
        }
    }
}
// Filter directly into each target grid. Keep thin strokes visible without a second resize.
fn resample(points: &[(usize, usize, f32)], w: usize, h: usize) -> Vec<u8> {
    let mut dst = vec![(0f32, 0f32); w * h];
    for &(x, y, v) in points {
        let fx = (x as f32 + 0.5) * w as f32 / 600. - 0.5;
        let fy = (y as f32 + 0.5) * h as f32 / 500. - 0.5;
        for j in fy.floor() as i32..=fy.floor() as i32 + 1 {
            for i in fx.floor() as i32..=fx.floor() as i32 + 1 {
                if i < 0 || j < 0 || i >= w as i32 || j >= h as i32 {
                    continue;
                }
                let wt = (1. - (fx - i as f32).abs()) * (1. - (fy - j as f32).abs());
                let Some((sum, peak)) = dst.get_mut(j as usize * w + i as usize) else {
                    continue;
                };
                *sum += v * wt;
                *peak = peak.max(v * wt.sqrt());
            }
        }
    }
    dst.into_iter()
        .map(|(sum, peak)| {
            let value = sum * (w * h) as f32 / 300000. * 1.65 + peak * 0.36;
            (value * (value / 180.).clamp(0.58, 1.)) as u8
        })
        .collect()
}
