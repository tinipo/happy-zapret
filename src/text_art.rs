pub struct Art {
    frames: Vec<Vec<u8>>,
}
const SIZES: [usize; 5] = [158, 106, 98, 170, 132];
impl Art {
    pub fn load() -> Self {
        // Saitamaar, 16 px. Each line stores a code point, advance and packed ink samples.
        let mut glyphs = HashMap::new();
        for row in include_str!("../assets/glyphs.txt").lines() {
            let mut numbers = row.split_whitespace().map(|s| s.parse::<usize>().unwrap());
            glyphs.insert(
                char::from_u32(numbers.next().unwrap() as u32).unwrap(),
                (numbers.next().unwrap(), numbers.collect::<Vec<_>>()),
            );
        }
        let mut frames = vec![];
        for frame in include_str!("../assets/pursuer.txt").split('\x0c') {
            let mut points = vec![];
            for (j, line) in frame.lines().enumerate() {
                let mut x = 0usize;
                for ch in line.chars() {
                    let (step, dots) = &glyphs[&ch];
                    for d in dots {
                        let p = d >> 8;
                        points.push((
                            (x + p % 20).saturating_sub(2),
                            18 * j + p / 20,
                            (d & 255) as f32,
                        ));
                    }
                    x += step;
                }
            }
            for w in SIZES {
                frames.push(resample(&points, w))
            }
        }
        assert_eq!(frames.len(), 8 * SIZES.len());
        Self { frames }
    }
    pub fn mask() -> Self {
        let mut points = vec![];
        for (y, l) in include_str!("../assets/mask.txt")
            .trim_start_matches('\u{feff}')
            .lines()
            .enumerate()
        {
            for (x, c) in l.chars().enumerate() {
                let bits = c as u32 - 0x2800;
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
        Self {
            frames: SIZES.map(|w| resample(&points, w)).to_vec(),
        }
    }
    pub fn frame(&self, elapsed: Duration) -> usize {
        (elapsed.as_millis() / 100 % (self.frames.len() / SIZES.len()) as u128) as usize
    }
}
// Filter directly into each target grid. Keep thin strokes visible without a second resize.
fn resample(points: &[(usize, usize, f32)], w: usize) -> Vec<u8> {
    let h = w * 5 / 6;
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
                let (sum, peak) = &mut dst[j as usize * w + i as usize];
                *sum += v * wt;
                *peak = peak.max(v * wt.sqrt());
            }
        }
    }
    dst.into_iter()
        .map(|(sum, peak)| (sum * (w * h) as f32 / 300000. * 1.8 + peak * 0.49) as u8)
        .collect()
}
