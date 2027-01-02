//! Use the same terminal faces on a fresh machine, without installing fonts.
use super::*;

#[cfg(feature = "terminal")]
#[path = "line_wrap.rs"]
mod line_wrap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Face {
    Body,
    Emphasis,
    Profile,
    System(bool, bool),
}

fn register(bytes: &'static [u8]) -> bool {
    let mut count = 0;
    let Ok(len) = u32::try_from(bytes.len()) else {
        return false;
    };
    // SAFETY: the embedded font is a static byte slice and count is writable.
    // GDI copies the bytes. Windows frees the private fonts on process exit.
    let handle = unsafe {
        AddFontMemResourceEx(
            bytes.as_ptr().cast(),
            len,
            null(),
            // The Windows binding types this output parameter as *const u32.
            &raw mut count,
        )
    };
    !handle.is_null() && count > 0
}

impl Face {
    pub(super) fn for_text(mono: bool, bold: bool) -> Self {
        static LOADED: LazyLock<bool> = LazyLock::new(|| {
            register(include_bytes!("../assets/JetBrainsMono-Regular.ttf"))
                && register(include_bytes!("../assets/JetBrainsMono-SemiBold.ttf"))
        });
        if !cfg!(feature = "terminal") || !*LOADED {
            Self::System(mono, bold)
        } else if bold {
            Self::Emphasis
        } else {
            Self::Body
        }
    }

    fn create(self, size: i32) -> HFONT {
        // Use the classic Windows family names for the two private faces.
        let (family, weight) = match self {
            Self::Body => ("JetBrains Mono", 400),
            Self::Emphasis => ("JetBrains Mono SemiBold", 600),
            Self::Profile | Self::System(true, true) => ("Consolas", 700),
            Self::System(true, false) => ("Consolas", 400),
            Self::System(false, bold) => ("Segoe UI", if bold { 600 } else { 400 }),
        };
        let width = match self {
            Self::Body | Self::Emphasis => (size * 55 + 50) / 100,
            _ => 0,
        };
        // SAFETY: the UTF-16 family name is terminated and lives through the
        // call. The returned font, if any, belongs to the canvas cache.
        unsafe {
            CreateFontW(
                -size,
                width,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                if cfg!(feature = "terminal") {
                    ANTIALIASED_QUALITY.into()
                } else {
                    CLEARTYPE_QUALITY.into()
                },
                0,
                w(family).as_ptr(),
            )
        }
    }
}

impl Canvas {
    fn select_type(&mut self, size: i32, face: Face) -> HGDIOBJ {
        let font = *self
            .fonts
            .entry((size, face))
            .or_insert_with(|| face.create(size));
        if font.is_null() {
            self.fonts.remove(&(size, face));
            return null_mut();
        }
        // SAFETY: the cached font remains alive for this DC and each caller
        // restores the previous selection before drawing another label.
        unsafe { SelectObject(self.dc, font) }
    }

    pub(crate) fn profile_name(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        size: i32,
        name: &str,
        color: u32,
    ) {
        self.typeset((x, y, width, size), name, color, Face::Profile, 0);
    }

    #[cfg(feature = "terminal")]
    pub(crate) fn numeric_width(&mut self, size: i32, text: &str) -> i32 {
        let old = self.select_type(self.z(size), Face::for_text(true, false));
        let b = w(text);
        let mut extent = SIZE::default();
        // SAFETY: the length excludes the terminator added by w(), extent
        // is writable and the previous font remains valid throughout.
        unsafe {
            if let Ok(len) = i32::try_from(b.len().saturating_sub(1)) {
                GetTextExtentPoint32W(self.dc, b.as_ptr(), len, &mut extent);
            }
            if !old.is_null() {
                SelectObject(self.dc, old);
            }
        }
        (extent.cx as f64 / self.scale).ceil() as i32
    }

    pub(super) fn typeset(
        &mut self,
        (x, y, width, size): (i32, i32, i32, i32),
        t: &str,
        color: u32,
        face: Face,
        align: u32,
    ) {
        let old = self.select_type(self.z(size), face);
        let mut b = w(caption(t));
        // Share the rounded right/bottom edges with fill() and show_art().
        // At fractional DPI, adding two rounded widths can leave a stale
        // column behind a right-aligned timer. Keep the original ALT geometry.
        let mut area = if face == Face::Profile {
            rect(self.z(x), self.z(y), self.z(width), self.z(size + 6))
        } else {
            self.bounds(x, y, width, size + 6)
        };
        // SAFETY: DrawTextW receives a terminated buffer and local RECT.
        // No DT_MODIFYSTRING flag is used. A failed selection leaves the
        // existing font in place.
        unsafe {
            SetTextColor(self.dc, ink(color));
            #[cfg(all(feature = "terminal", test))]
            {
                let mut extent = SIZE::default();
                if GetTextExtentPoint32W(self.dc, b.as_ptr(), b.len() as i32 - 1, &mut extent) != 0
                    && extent.cx > area.right - area.left
                {
                    self.clipped
                        .push((caption(t), extent.cx, area.right - area.left));
                }
            }
            DrawTextW(
                self.dc,
                b.as_mut_ptr(),
                -1,
                &mut area,
                align | DT_NOPREFIX | DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER,
            );
            if !old.is_null() {
                SelectObject(self.dc, old);
            }
        }
    }
}

#[cfg(all(test, feature = "terminal"))]
#[test]
fn typography_numbers_fit_with_units_in_both_layouts() {
    for scale in [0.75, 1., 1.25, 4. / 3., 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        for (size, width) in [(25, 92), (40, 143)] {
            let score = c.numeric_width(size, "100");
            let units = c.numeric_width(13, "/ 100");
            assert!(
                score + 5 + units <= width,
                "scale={scale} score={score} units={units}"
            );
        }
        for (size, width) in [(23, 113), (38, 241)] {
            for value in ["99", "999", "1000"] {
                assert!(c.numeric_width(size, value) + 5 + c.numeric_width(13, "мс") <= width);
            }
        }
    }
}

#[cfg(all(test, feature = "terminal"))]
#[test]
fn typography_both_alphabets_in_both_weights_and_classic_profile() {
    let mut c = Canvas::scaled(620, 172, 1.);
    let letters = "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдеёжзийклмнопрстуфхцчшщъыьэюяABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789[]#·×…↗→";
    for (face, expected) in [
        (Face::for_text(true, false), "JetBrains Mono"),
        (Face::for_text(true, true), "JetBrains Mono SemiBold"),
        (Face::Profile, "Consolas"),
    ] {
        let old = c.select_type(15, face);
        // SAFETY: both output buffers have the exact capacities passed to GDI.
        unsafe {
            let mut family = [0; 64];
            let n = GetTextFaceW(c.dc, 64, family.as_mut_ptr());
            assert!(n > 0);
            let name = String::from_utf16_lossy(&family[..n as usize]);
            assert_eq!(name.trim_end_matches('\0'), expected);
            if face != Face::Profile {
                let text = letters.encode_utf16().collect::<Vec<_>>();
                let mut ids = vec![0; text.len()];
                assert_eq!(
                    GetGlyphIndicesW(
                        c.dc,
                        text.as_ptr(),
                        text.len() as i32,
                        ids.as_mut_ptr(),
                        GGI_MARK_NONEXISTING_GLYPHS
                    ),
                    text.len() as u32
                );
                let missing = letters
                    .chars()
                    .zip(ids)
                    .filter(|(_, id)| matches!(id, 0 | 0xffff))
                    .map(|(ch, _)| ch)
                    .collect::<String>();
                assert!(missing.is_empty(), "{name}: {missing}");
            }
            SelectObject(c.dc, old);
        }
    }
}
