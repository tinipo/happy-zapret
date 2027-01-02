use super::*;

#[test]
fn malformed_canvas_sizes_fail_before_touching_gdi() {
    for (width, height, scale) in [
        (0, 100, 1.),
        (640, -1, 1.),
        (1, 1, f64::INFINITY),
        (1, 1, f64::NAN),
        (640, 480, 0.),
        (i32::MAX, 2, 1.),
        (65_536, 16_384, 1.),
    ] {
        assert!(Canvas::try_scaled(width, height, scale).is_err());
    }
    assert_eq!(Canvas::fit(912, 608, 0, 0, 0), 1.);
}

#[test]
fn tiny_work_area_and_clipped_updates_do_not_panic() {
    let mut c = Canvas::scaled(912, 608, Canvas::fit(912, 608, 96, 1, 9));
    c.start();
    c.starfield(0, 0, 211, 0.);
    c.girl(&Art::load(), 0, 0, usize::MAX, 211);
    c.encode(u32::MAX, Some(rect(-20, -20, 40, 40)));
    c.encode(87, Some(rect(-80, -80, 2, 2)));
    assert_eq!(c.pixels(), vec![90]);
    assert_eq!(c.slider(i32::MIN, 95), 0);
    assert_eq!(c.slider(i32::MAX, 95), 95);
}

#[test]
fn embedded_animation_has_all_eight_poses() {
    let frames = Art::load().render(120, 100);
    assert_eq!(frames.len(), 8);
    assert!(frames
        .iter()
        .all(|f| f.len() == 12_000 && f.iter().any(|&v| v > 0)));
    assert!(frames.windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(STARS.lines().count(), 23);
}

#[test]
fn premultiplication_matches_all_opacities_and_intensities() {
    for alpha in 0..=255 {
        for channel in [0, 8, 16] {
            let mut row: Vec<u32> = (0..259)
                .map(|i| {
                    let v = i % 256;
                    0xa5000000 | gray(v / 3) | (v << channel)
                })
                .collect();
            let raw = row.clone();
            encode_color(&mut row, alpha);
            for (p, src) in row.iter().zip(&raw) {
                let rgb = src & 0x00ffffff;
                let v = (rgb & 255).max((rgb >> 8) & 255).max(rgb >> 16);
                assert_eq!(*p, rgb | ((alpha + (255 - alpha) * v / 255) << 24));
            }
        }
    }
}

#[test]
#[cfg(feature = "terminal")]
fn button_labels_remain_legible_over_white_desktops() {
    for scale in [0.75, 1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(340, 144, scale);
        c.accent = WHITE;
        for alpha in [12, 255] {
            c.start();
            c.primary(35, 16, 270, 48, "проверяю в фоне", "");
            c.primary(35, 80, 270, 48, "проверить связь", "check");
            assert!(c.clipped.is_empty());
            assert!(c.hit(c.z(150), c.z(40)).is_empty());
            c.encode(alpha, None);
            // SAFETY: the encoder flushed GDI. This copies only the owned DIB.
            let image = || unsafe {
                std::slice::from_raw_parts(c.bits, (c.width * c.height) as usize).to_vec()
            };
            let before = image();
            for (top, dark) in [(16, false), (80, true)] {
                let area = c.bounds(74, top + 14, 192, 20);
                let mut min = 255;
                let mut max = 0;
                let mut smooth = 0;
                for y in area.top..area.bottom {
                    for x in area.left..area.right {
                        let p = before[(y * c.width + x) as usize];
                        let a = p >> 24;
                        assert!(a >= if dark { 237 } else { 173 });
                        let v = (p & 255) + (255 - a);
                        min = min.min(v);
                        max = max.max(v);
                        smooth += usize::from((120..174).contains(&(p & 255)));
                    }
                }
                assert!(
                    max - min > 105 && smooth > 10,
                    "alpha {alpha} scale {scale} dark={dark} range={min}..{max} soft={smooth}"
                );
            }
            c.encode(alpha, Some(c.bounds(38, 24, 170, 94)));
            assert!(image() == before);
        }
    }
}

#[test]
fn dirty_rectangles_are_exact_and_do_not_accumulate() {
    for scale in [0.75, 1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(430, 322, scale);
        #[cfg(feature = "terminal")]
        {
            c.accent = WHITE;
        }
        for alpha in [12, 87, 255] {
            c.start();
            c.fill(80, 40, 120, 67, 180);
            // SAFETY: the encoder flushed GDI. This copies only the owned DIB.
            let image = || unsafe {
                std::slice::from_raw_parts(c.bits, (c.width * c.height) as usize).to_vec()
            };
            c.encode(alpha, None);
            let first = image();
            let w = c.width as usize;
            let n = first.len();
            for corner in [0, w - 1, n - w, n - 1] {
                assert_eq!(first[corner], first[w / 2]);
                assert_ne!(first[corner], 0);
            }
            c.encode(alpha, None);
            assert!(first == image());
            for (x, y, w, h) in [(0, 0, 66, 100), (81, 41, 118, 65), (369, 241, 61, 81)] {
                c.fill(x, y, w, h, 193);
                c.fill(x, y, w, h, if x == 81 { 180 } else { 0 });
                c.encode(alpha, Some(c.bounds(x, y, w, h)));
                assert!(first == image(), "scale={scale} alpha={alpha} x={x}");
            }
            assert!(first
                .iter()
                .all(|p| [0, 8, 16].iter().all(|s| (p >> s) & 255 <= p >> 24)));
            if alpha == 255 {
                assert!(first.iter().all(|p| p >> 24 == 255));
            }
        }
    }
}

#[cfg(feature = "terminal")]
#[test]
fn replacing_a_button_preserves_only_the_current_label_contrast() {
    let mut c = Canvas::scaled(340, 144, 1.);
    c.accent = WHITE;
    c.start();
    c.primary(35, 16, 270, 48, "проверить связь", "check");
    let index = 27 * c.width as usize + 50;
    assert!(c.frame_pixels(12)[index] >> 24 >= 237);
    c.primary(35, 16, 270, 48, "проверяю в фоне", "");
    let replaced = c.frame_pixels(12);
    assert_eq!(replaced[index] >> 24, 173);
    c.start();
    c.primary(35, 16, 270, 48, "проверяю в фоне", "");
    assert!(replaced == c.frame_pixels(12));
    c.start();
    assert_eq!(c.frame_pixels(12)[index] >> 24, 12);
}

#[test]
#[ignore = "requires Windows Composition on a desktop"]
fn sequential_ui_threads_keep_their_own_compositor() -> Result<()> {
    for _ in 0..4 {
        // SAFETY: this test creates and destroys each hidden HWND on the
        // thread that owns the corresponding COM apartment.
        std::thread::spawn(|| unsafe {
            let ui = UiComposition::new();
            let main = super::super::ui::composition_test_window();
            ensure!(!main.is_null());
            let result = (|| -> Result<()> {
                let mut surface = Surface::default();
                let child = surface.target(&ui, main, 65, 255);
                ensure!(child != main && surface.has_backdrop());
                for strength in [30, 65, 95] {
                    let popup = super::super::ui::composition_test_window();
                    ensure!(!popup.is_null());
                    let mut toast = Surface::default();
                    let other = toast.target(&ui, popup, strength, 255);
                    drop(toast);
                    DestroyWindow(popup);
                    ensure!(other != popup && IsWindow(other) == 0);
                    ensure!(surface.target(&ui, main, strength, 120) == child);
                    ensure!(IsWindow(child) != 0 && surface.available());
                }
                Ok(())
            })();
            DestroyWindow(main);
            result
        })
        .join()
        .expect("UI thread panicked")?;
    }
    Ok(())
}

#[test]
#[ignore = "requires Windows Composition, creates a hidden native test window"]
fn host_effects() -> Result<()> {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(h: HWND, key: u32, value: *mut i32, size: u32) -> i32;
    }
    // SAFETY: the test owns all its hidden HWNDs and supplies sized, writable
    // outputs for DWM and GetClientRect.
    unsafe {
        let composition = UiComposition::new();
        let h = super::super::ui::composition_test_window();
        ensure!(!h.is_null());
        let res = (|| -> Result<()> {
            let mut surface = Surface::default();
            let mut corners = 0;
            if DwmGetWindowAttribute(h, 33, &mut corners, 4) >= 0 {
                ensure!(corners == 1, "Windows is overriding square corners");
            }
            ensure!(surface.target(&composition, h, 0, 255) == h);
            ensure!(!surface.has_backdrop());
            for (w, height) in [(912, 608), (430, 322), (448, 224)] {
                let mut c = Canvas::scaled(w, height, 1.);
                c.start();
                c.button((30, 60, 160, 40), "проверить", "check", 0);
                for strength in [65, 0, 15, 100] {
                    let child = surface.target(&composition, h, strength, 255);
                    ensure!(surface.available() && child != h);
                    let b = surface.backdrop.as_ref().unwrap();
                    ensure!(b.visual.Clip().is_err());
                    if strength == 0 {
                        ensure!(b.visual.Opacity()? == 0.);
                    }
                    c.show(child, if strength == 0 { 255 } else { 89 }, 255);
                    let mut bounds = RECT::default();
                    ensure!(GetClientRect(child, &mut bounds) != 0);
                    ensure!(
                        bounds.right == w && bounds.bottom == height,
                        "layer size mismatch"
                    );
                }
            }
            println!(
                "Host backdrop OK, Gaussian={}",
                surface.backdrop.as_ref().unwrap().effect.is_some()
            );
            let mut canvas = Canvas::scaled(430, 322, 1.);
            canvas.start();
            canvas.button((30, 60, 160, 40), "проверить", "check", 0);
            for _ in 0..8 {
                let old = surface.target(&composition, h, 65, 255);
                ensure!(old != h && GetParent(old) == h);
                surface.release_on_black(h);
                ensure!(IsWindow(old) == 0 && !surface.has_backdrop());
                ensure!(GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0);
                ensure!(surface.target(&composition, h, 0, 255) == h);
                canvas.show(h, 255, 255);
                let mut bounds = RECT::default();
                ensure!(GetClientRect(h, &mut bounds) != 0);
                ensure!(bounds.right == 430 && bounds.bottom == 322);
                let child = surface.target(&composition, h, 65, 255);
                ensure!(child != h && surface.available());
                canvas.show(child, 89, 255);
            }
            Ok(())
        })();
        DestroyWindow(h);
        res
    }
}

#[cfg(feature = "terminal")]
impl Canvas {
    pub(crate) fn frame_pixels(&self, alpha: u32) -> Vec<u32> {
        self.encode(alpha, None);
        // SAFETY: the encoder flushed GDI. Copy the checked DIB before repainting.
        unsafe {
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize).to_vec()
        }
    }

    // Test background is synthetic. No screenshots of the user's desktop.
    pub(crate) fn preview(&self, name: &str, alpha: u32) {
        self.preview_opacity(name, alpha, 255);
    }

    pub(crate) fn preview_opacity(&self, name: &str, alpha: u32, opacity: u8) {
        self.encode(alpha, None);
        // SAFETY: the DIB is flushed by encode and remains unchanged until
        // this read-only preview has been copied.
        let pixels =
            unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize) };
        let pad = 32;
        let (w, h) = (self.width + pad * 2, self.height + pad * 2);
        let mut data = Vec::with_capacity((w * h * 3) as usize);
        for y in -pad..self.height + pad {
            for x in -pad..self.width + pad {
                let inner = (0..self.width).contains(&x) && (0..self.height).contains(&y);
                let u = x as f32 / self.width as f32;
                let v = y as f32 / self.height as f32;
                let p = if inner {
                    pixels[(y * self.width + x) as usize]
                } else {
                    0
                };
                let ribbon = |d: f32| (-d * d).exp();
                let a = ribbon((u - 0.8 - 0.32 * v) / 0.28);
                let b = ribbon((u + 0.25 * v - 0.11) / 0.22);
                let c = ribbon((u - 0.72 + 0.42 * v) / 0.052);
                for (i, bg) in [
                    18. + 36. * a + 57. * b + 7. * c,
                    19. + 55. * a + 38. * b + 11. * c,
                    25. + 80. * a + 66. * b + 19. * c,
                ]
                .into_iter()
                .enumerate()
                {
                    let color = (p >> (16 - 8 * i)) & 255;
                    let bg = if name.ends_with("daylight") {
                        [196. + 42. * b, 212. + 27. * a, 223. + 25. * b][i]
                    } else {
                        bg
                    };
                    let coverage = f32::from(opacity) / 255.;
                    data.push(
                        (color as f32 * coverage + bg * (1. - coverage * (p >> 24) as f32 / 255.))
                            .round() as u8,
                    );
                }
            }
        }
        let mut enc = png::Encoder::new(
            fs::File::create(format!("target/{name}.png")).unwrap(),
            w as _,
            h as _,
        );
        enc.set_color(png::ColorType::Rgb);
        enc.write_header().unwrap().write_image_data(&data).unwrap();
    }
}
