const LOOK_FILE: &str = "appearance.txt";
// Read-only migration of both release and preview files. New saves keep the
// background in the same atomic record as the sliders and the toggles.
const LEGACY_BACKGROUND: &str = "glass.txt";
const LEGACY_PREVIEW: &str = "preview-glass.txt";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Background {
    #[default]
    Blur,
    Black,
}
impl Background {
    fn system() -> Self {
        use windows_sys::Win32::System::Registry::*;
        let mut enabled = 1u32;
        let mut len = size_of_val(&enabled) as u32;
        // SAFETY: Both NUL-terminated strings live through the call. The output is
        // a writable DWORD and len starts at its exact capacity in bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
                w("EnableTransparency").as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&mut enabled as *mut u32).cast(),
                &mut len,
            )
        };
        if status == 0 && enabled == 0 {
            Self::Black
        } else {
            Self::Blur
        }
    }

    fn migrate(value: &str, fallback: Self) -> Self {
        match value.trim() {
            "0" => Self::Blur,
            "2" => Self::Black,
            _ => fallback,
        }
    }

    fn marker(self) -> &'static str {
        match self {
            Self::Blur => "blur",
            Self::Black => "black",
        }
    }

    fn options() -> [(Self, &'static str, &'static str); 2] {
        [
            (Self::Blur, "Размытие", "bg-blur"),
            (Self::Black, "Чёрный", "bg-black"),
        ]
    }
}

// R1–R6 stored preferences separately. Preserve the most recent choice on
// upgrade, then continue writing to the normal settings files.
fn look_path(dir: &Path, name: &str, preview: &str) -> P {
    let stable = dir.join(name);
    let candidate = dir.join(preview);
    let modified = |file: &Path| fs::metadata(file).and_then(|m| m.modified()).ok();
    if cfg!(feature = "terminal") && modified(&candidate) > modified(&stable) {
        candidate
    } else {
        stable
    }
}
#[derive(Clone, Copy)]
struct Look {
    background: Background,
    opacity: u32,
    blur: usize,
    art: usize,
    compact: bool,
    motion: bool,
    animate_art: bool,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            background: Background::Blur,
            opacity: 65,
            blur: 75,
            art: 1,
            compact: false,
            motion: true,
            animate_art: true,
        }
    }
}
impl Look {
    fn marker(text: &str) -> Option<Background> {
        match text.split_whitespace().next_back()? {
            "blur" => Some(Background::Blur),
            "black" => Some(Background::Black),
            _ => None,
        }
    }

    fn load(dir: &Path, fallback: Background) -> Self {
        let text = read(look_path(dir, LOOK_FILE, "preview-look.txt"));
        let background = Self::marker(&text).unwrap_or_else(|| {
            Background::migrate(
                &read(look_path(dir, LEGACY_BACKGROUND, LEGACY_PREVIEW)),
                fallback,
            )
        });
        Self::from_saved(&text, background)
    }

    // Old five-field settings could combine blur with an unintentional zero.
    // Modern files explicitly preserve a zero on the blur slider.
    fn from_saved(text: &str, background: Background) -> Self {
        let mut look = Self::parse(text);
        look.background = background;
        if !text.split_whitespace().any(|v| v == "v2") {
            if look.opacity == 42 {
                look.opacity = Self::default().opacity;
            }
            if background == Background::Blur && look.blur == 0 {
                look.blur = Self::default().blur;
                if look.opacity >= 90 {
                    look.opacity = Self::default().opacity;
                }
            }
        }
        look
    }
    fn parse(text: &str) -> Self {
        // Keep the five numeric positions fixed. Skipping a corrupt field could
        // reinterpret all following settings, including the animation toggles.
        let mut fields = text.split_whitespace();
        let values: [Option<u32>; 5] = std::array::from_fn(|_| fields.next()?.parse().ok());
        if let [Some(opacity), Some(blur), Some(art), Some(compact), Some(motion)] = values {
            if fields.any(|field| field.parse::<u32>().is_ok()) {
                return Self::default();
            }
            Self {
                background: Self::marker(text).unwrap_or_default(),
                opacity: opacity.clamp(5, 100),
                // Migrate the former system/acrylic/ordinary presets on read.
                blur: match blur {
                    1 => 75,
                    2 => 100,
                    3 => 65,
                    n => (n.min(100) / 5 * 5) as usize,
                },
                art: art.min(3) as usize,
                compact: compact == 1,
                motion: motion == 1,
                // Older files used a single switch. Keep their visible state until either toggle changes.
                animate_art: text
                    .split_whitespace()
                    .find_map(|s| match s {
                        "play" => Some(true),
                        "still" => Some(false),
                        _ => None,
                    })
                    .unwrap_or(motion == 1),
            }
        } else {
            Self::default()
        }
    }
    fn encode(self) -> String {
        let mut text = format!(
            "{} {} {} {} {} v2",
            self.opacity, self.blur, self.art, self.compact as u8, self.motion as u8
        );
        if self.animate_art != self.motion {
            text.push_str(if self.animate_art { " play" } else { " still" });
        }
        text.push(' ');
        text.push_str(self.background.marker());
        text
    }
    fn save(self) -> Result<()> {
        atomic(home().join(LOOK_FILE), self.encode())
    }
}
impl App {
    fn home_page(&self) -> Page {
        if self.look.compact {
            Compact
        } else {
            Main
        }
    }
    fn blur_strength(&self) -> usize {
        if self.look.background == Background::Blur && self.look.opacity < 100 {
            self.look.blur
        } else {
            0
        }
    }

    fn transparency_enabled(&self) -> bool {
        self.look.background == Background::Blur && (self.can_blur || self.look.blur == 0)
    }

    fn alpha(&self) -> u32 {
        if self.look.background == Background::Black || (!self.can_blur && self.blur_strength() > 0)
        {
            255
        } else {
            self.look.opacity * 255 / 100
        }
    }
    fn art_at(&self, c: &mut Canvas, x: i32, y: i32, width: i32) {
        match self.look.art {
            0 | 2 => {
                if let Some(art) = &self.art {
                    c.girl(art, x, y, self.frame, width)
                }
            }
            1 => c.starfield(
                x,
                y,
                width,
                if self.look.animate_art {
                    self.art_time
                } else {
                    0.0
                },
            ),
            _ => {}
        }
    }
    fn stars(&self, c: &mut Canvas, x: i32, y: i32, size: i32) {
        c.icon(x, y, size);
        if self.work.is_some() && self.look.motion {
            let a = self.tick as f64 * 0.45;
            let r = size as f64 * 0.58;
            c.t(
                x + size / 2 + (r * a.cos()) as i32 - 4,
                y + size / 2 + (r * a.sin()) as i32 - 8,
                12,
                11,
                "+",
            );
        }
    }
    fn meter(c: &mut Canvas, x: i32, y: i32, w: i32, q: i32) {
        c.text(
            (x, y, w, 17),
            &format!("{} / 100", val(q)),
            245,
            true,
            true,
            2,
        );
        c.fill(x, y + 29, w, 3, 44);
        c.fill(x, y + 29, w * q.max(0) / 100, 3, 248);
        c.target(x, y, w, 34, "rating");
    }
    fn settings_art(&self, c: &mut Canvas) {
        if self.look.art == 0 {
            self.art_at(c, 573, 73, 204)
        } else {
            self.art_at(c, 579, 76, 192)
        }
    }
    fn appearance(&self, c: &mut Canvas) {
        c.icon(25, 9, 34);
        c.t(69, 17, 300, 17, "настройки");
        c.fill(24, 55, 864, 1, 80);
        c.text((25, 68, 412, 24), "Внешний вид", 255, false, true, 0);
        c.label(
            26,
            112,
            462,
            14,
            if self.look.background == Background::Blur && !self.can_blur {
                "размытие недоступно"
            } else if self.look.background == Background::Blur && self.look.opacity == 100 {
                "увеличьте прозрачность, чтобы увидеть фон"
            } else {
                "общие настройки окна и уведомления"
            },
        );
        for (i, (kind, label, action)) in Background::options().into_iter().enumerate() {
            c.button(
                (24 + 219 * i as i32, 151, 207, 36),
                label,
                action,
                i32::from(self.look.background == kind),
            );
        }
        for (y, label, value, limit, enabled, minus, plus, prefix) in [
            (
                211,
                "прозрачность",
                100 - self.look.opacity as usize,
                95,
                self.transparency_enabled(),
                "opacity+",
                "opacity-",
                "trans",
            ),
            (
                263,
                "сила блюра",
                self.look.blur,
                100,
                self.look.background == Background::Blur && self.can_blur,
                "blur-",
                "blur+",
                "strength",
            ),
        ] {
            c.label(25, y + 7, 131, 15, label);
            c.button(
                (321, y, 36, 36),
                "−",
                if enabled && value > 0 { minus } else { "" },
                0,
            );
            let text = if enabled {
                format!("{value}%")
            } else {
                "—".into()
            };
            c.text((357, y + 7, 57, 15), &text, 255, true, true, 1);
            c.button(
                (414, y, 36, 36),
                "+",
                if enabled && value < limit { plus } else { "" },
                0,
            );
            c.fill(163, y + 17, 143, 3, 56);
            if enabled {
                let end = (142 * value / limit) as i32;
                c.fill(163, y + 17, end.max(1), 3, 230);
                c.fill(161 + end, y + 12, 5, 13, 255);
                c.target(159, y, 151, 36, prefix);
            }
        }
        self.settings_art(c);
        for x in [538, 798] {
            for y in [59, 234] {
                c.t(x, y, 15, 14, "+")
            }
        }
        c.button((462, 263, 426, 36), "Пример уведомления", "sample", 0);
        c.fill(24, 315, 864, 1, 75);
        c.t(25, 328, 270, 14, "анимация");
        // Four equal columns. Spanning buttons include the inner gutter.
        let mut cell = |col: i32, row: i32, span: i32, label: &str, id: &str, style| {
            c.button(
                (24 + 219 * col, 360 + 48 * row, 219 * span - 12, 36),
                label,
                id,
                style,
            );
        };
        for (i, (text, id)) in [
            ("pursuer", "art0"),
            ("звёзды", "art1"),
            ("маска", "art2"),
            ("скрыть", "art3"),
        ]
        .into_iter()
        .enumerate()
        {
            cell(
                i as i32,
                0,
                1,
                text,
                id,
                if self.look.art == i { 1 } else { 0 },
            );
        }
        let toggle = |on: bool, label: &str| format!("[{}]  {label}", if on { "×" } else { " " });
        cell(
            0,
            1,
            1,
            &toggle(self.look.motion, "эффекты интерфейса"),
            "motion",
            0,
        );
        cell(
            1,
            1,
            1,
            &toggle(self.look.animate_art, "анимация"),
            "art-motion",
            0,
        );
        cell(
            2,
            1,
            2,
            &toggle(self.look.compact, "компактное окно"),
            "compact",
            0,
        );
        cell(
            0,
            2,
            2,
            &toggle(self.auto_update, "автообновление при запуске"),
            "auto_update",
            0,
        );
        cell(
            2,
            2,
            2,
            &toggle(self.tg_start, "tgwsproxy при входе в windows"),
            "tg_start",
            0,
        );
        let suffix = if self.search.width == 1 {
            "профиль"
        } else {
            "профиля"
        };
        cell(
            0,
            3,
            1,
            &format!("поиск · {} {suffix}", self.search.width),
            "width",
            0,
        );
        cell(
            1,
            3,
            1,
            &toggle(self.search.enabled, "мониторинг · 15 с"),
            "watch-toggle",
            0,
        );
        let swap = if self.search.auto {
            "замена · автоматически"
        } else {
            "замена · ctrl + alt + L"
        };
        cell(2, 3, 2, swap, "swap-mode", 0);
        cell(0, 4, 1, "сбросить вид", "defaults", 2);
        cell(3, 4, 1, "готово", "close", 1);
    }
    fn compact_view(&self, c: &mut Canvas) {
        self.logo(c, Compact);
        c.t(50, 14, 115, 15, NAME);
        c.button((164, 6, 110, 40), "Развернуть", "expand", 2);
        c.button((277, 6, 40, 40), "⚙", "settings", 2);
        c.fill(18, 51, 394, 1, 80);
        self.compact_metrics(c);
        self.art_at(c, 303, 58, 98);
        self.compact_status(c);
        c.button(
            (18, 266, 191, 38),
            if self.work.is_some() {
                "Отменить"
            } else {
                "Проверить"
            },
            if self.work.is_some() {
                "cancel"
            } else {
                "check"
            },
            1,
        );
        c.button(
            (221, 266, 191, 38),
            if self.release.is_some() {
                "Обновления"
            } else {
                "Замеры  →"
            },
            if self.release.is_some() {
                "updates"
            } else {
                "details"
            },
            0,
        );
    }
    fn style_action(&mut self, id: &str) -> Result<()> {
        match id {
            "settings" => {
                self.page = Settings;
                self.visible = true;
                self.toast = false;
                return Ok(());
            }
            "sample" => {
                self.notice = None;
                self.toast = true;
                self.until = Some(Instant::now() + ms(2500));
                return Ok(());
            }
            "bg-blur" | "bg-black" | "defaults" => {
                let next = match id {
                    "defaults" => Look {
                        background: Background::system(),
                        ..Look::default()
                    },
                    "bg-black" => Look {
                        background: Background::Black,
                        ..self.look
                    },
                    _ => Look {
                        background: Background::Blur,
                        ..self.look
                    },
                };
                next.save()?;
                self.look = next;
                if id == "defaults" {
                    self.art = None;
                }
                self.frame = 0;
                return Ok(());
            }
            "opacity+" => self.look.opacity = ((self.look.opacity / 5 + 1) * 5).min(100),
            "opacity-" => self.look.opacity = ((self.look.opacity - 1) / 5 * 5).max(5),
            "blur-" => self.look.blur = self.look.blur.saturating_sub(5),
            "blur+" => self.look.blur = (self.look.blur + 5).min(100),
            "motion" => self.look.motion = !self.look.motion,
            "art-motion" => self.look.animate_art = !self.look.animate_art,
            "compact" => self.look.compact = !self.look.compact,
            "expand" => {
                self.look.compact = false;
                self.page = Main
            }
            "art0" => {
                self.art = Some(Art::load());
                self.look.art = 0;
            }
            "art1" => {
                self.look.art = 1;
                self.art = None;
            }
            "art3" => {
                self.look.art = 3;
                self.art = None;
            }
            "art2" => {
                self.art = Some(Art::mask());
                self.look.art = 2;
            }
            "tg_start" => {
                let enabled = !self.tg_start;
                atomic(home().join("tg-start.txt"), if enabled { "1" } else { "0" })?;
                self.tg_start = enabled;
                return Ok(());
            }
            "auto_update" => {
                let enabled = !self.auto_update;
                atomic(
                    home().join("auto-update.txt"),
                    if enabled { "1" } else { "0" },
                )?;
                self.auto_update = enabled;
                self.auto_pending = false;
                return Ok(());
            }
            _ => return Ok(()),
        }
        self.frame = 0;
        self.look.save()
    }
}
