// Decode only while a window is open. Keep bounded monochrome frames for both sizes.
impl Art {
    pub fn custom(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= 12 * 1024 * 1024, "GIF больше 12 МБ");
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        opts.check_frame_consistency(true);
        let mut reader = opts.read_info(bytes).context("Не удалось открыть GIF")?;
        let (w, h) = (reader.width() as usize, reader.height() as usize);
        ensure!(
            w * h > 0 && w * h <= 4_194_304,
            "Размер GIF должен быть до 4 Мп"
        );
        let mut src = vec![0u8; w * h];
        let mut frames = vec![];
        let mut ends = vec![];
        let mut elapsed = 0;
        while let Some(f) = reader.read_next_frame()? {
            ensure!(
                ends.len() < 300 && (ends.len() + 1) * w * h <= 100_000_000,
                "Уменьшите разрешение или число кадров GIF"
            );
            let prev = (f.dispose == gif::DisposalMethod::Previous).then(|| src.clone());
            let (fw, fh, x, y) = (
                f.width as usize,
                f.height as usize,
                f.left as usize,
                f.top as usize,
            );
            ensure!(
                fw > 0 && fh > 0 && x + fw <= w && y + fh <= h,
                "Некорректный кадр GIF"
            );
            for (i, p) in f.buffer.chunks_exact(4).enumerate() {
                if p[3] != 0 {
                    src[(y + i / fw) * w + x + i % fw] =
                        ((54 * p[0] as u32 + 183 * p[1] as u32 + 19 * p[2] as u32) >> 8) as u8;
                }
            }
            elapsed += if f.delay == 0 {
                100
            } else {
                u128::from(f.delay) * 10
            };
            ends.push(elapsed);
            for (a, b) in [(211usize, 176usize), (106, 88)] {
                let mut out = vec![0; a * b];
                let dw = a.min(b * w / h).max(1);
                let dh = b.min(a * h / w).max(1);
                for j in 0..dh {
                    for i in 0..dw {
                        out[((b - dh) / 2 + j) * a + (a - dw) / 2 + i] =
                            src[(j * h / dh) * w + i * w / dw];
                    }
                }
                frames.push(out);
            }
            if let Some(old) = prev {
                src = old
            } else if f.dispose == gif::DisposalMethod::Background {
                for j in y..y + fh {
                    src[j * w + x..j * w + x + fw].fill(0)
                }
            }
        }
        ensure!(!ends.is_empty(), "В GIF нет кадров");
        Ok(Self { frames, ends })
    }
}
#[test]
fn gif_import() {
    let gif = Art::custom(include_bytes!("../assets/animation.gif")).unwrap();
    assert_eq!(gif.frame(ms(801)), 0);
    assert!(Art::custom(b"not a GIF").is_err());
}
