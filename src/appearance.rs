#[derive(Clone, Copy)]
struct Look {
    opacity: u32,
    blur: usize,
    art: usize,
    compact: bool,
    motion: bool,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            opacity: 42,
            blur: 1,
            art: 0,
            compact: false,
            motion: true,
        }
    }
}
impl Look {
    fn load() -> Self {
        let text = read(home().join("appearance.txt"));
        let values: Vec<_> = text
            .split_whitespace()
            .filter_map(|s| s.parse::<u32>().ok())
            .collect();
        if let [opacity, blur, art, compact, motion] = values[..] {
            Self {
                opacity: opacity.clamp(15, 100),
                blur: blur.min(2) as usize,
                art: art.min(3) as usize,
                compact: compact == 1,
                motion: motion == 1,
            }
        } else {
            Self::default()
        }
    }
    fn save(self) -> Result<()> {
        atomic(
            home().join("appearance.txt"),
            format!(
                "{} {} {} {} {}",
                self.opacity, self.blur, self.art, self.compact as u8, self.motion as u8
            ),
        )
    }
}
fn gif_file(path: &Path) -> Result<(Vec<u8>, Art)> {
    use std::io::Read;
    let mut b = Vec::new();
    fs::File::open(path)?
        .take(12 * 1024 * 1024 + 1)
        .read_to_end(&mut b)?;
    let art = Art::custom(&b)?;
    Ok((b, art))
}
impl App {
    fn home_page(&self) -> Page {
        if self.look.compact {
            Compact
        } else {
            Main
        }
    }
    fn alpha(&self) -> u32 {
        if self.glass == 2 {
            244
        } else {
            self.look.opacity * 255 / 100
        }
    }
    fn art_at(&self, c: &mut Canvas, x: i32, y: i32, width: i32) {
        let t = if self.look.motion {
            self.tick as f64 / 8.0
        } else {
            0.0
        };
        match self.look.art {
            0 | 2 => c.girl(&self.art, x, y, self.frame, width <= 106, width),
            1 => {
                for i in 0..7 {
                    let a = t * 0.55 + i as f64 * std::f64::consts::TAU / 7.;
                    let fx = x + width / 2 + (a.cos() * width as f64 * 0.38) as i32;
                    let fy = y + width * 5 / 12 + ((a * 2.).sin() * width as f64 * 0.25) as i32;
                    let n = (width / 13) + (a.sin() * 4.) as i32;
                    c.text(
                        fx - 12,
                        fy - n / 2,
                        24,
                        n.max(9),
                        if i % 3 == 0 { "✦" } else { "+" },
                        220,
                        true,
                        false,
                        1,
                    );
                }
                c.icon(x + width * 3 / 8, y + width * 7 / 24, width / 4);
            }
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
    fn meter(&self, c: &mut Canvas, x: i32, y: i32, w: i32) {
        let q = quality(&self.data);
        c.text(
            x,
            y,
            w,
            17,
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
    fn appearance(&self, c: &mut Canvas) {
        c.icon(22, 9, 32);
        c.t(65, 17, 300, 17, "ОФОРМЛЕНИЕ  /  TEST");
        c.fill(24, 56, 592, 1, 80);
        c.text(25, 75, 322, 24, "Внешний вид", 255, false, true, 0);
        c.label(26, 113, 340, 14, "Общие настройки окна и уведомления");
        for (i, s) in ["Блюр", "Стекло", "Тёмный"].iter().enumerate() {
            c.button(
                25 + 110 * i as i32,
                152,
                102,
                34,
                s,
                &format!("bg{i}"),
                if self.glass == i { 1 } else { 0 },
            );
        }
        c.label(26, 210, 165, 16, "Прозрачность");
        let enabled = self.glass != 2;
        c.button(
            195,
            203,
            36,
            32,
            "−",
            if enabled { "opacity+" } else { "" },
            0,
        );
        c.text(
            235,
            209,
            71,
            15,
            &if enabled {
                format!("{}%", 100 - self.look.opacity)
            } else {
                "—".into()
            },
            255,
            true,
            true,
            1,
        );
        c.button(
            309,
            203,
            36,
            32,
            "+",
            if enabled { "opacity-" } else { "" },
            0,
        );
        c.label(26, 263, 150, 16, "Размытие");
        c.button(
            181,
            254,
            164,
            36,
            if self.glass != 0 {
                "Выкл."
            } else {
                ["Выкл.", "Обычное", "Акрил"][self.look.blur]
            },
            if self.glass == 0 { "blur" } else { "" },
            0,
        );
        self.art_at(c, 385, 75, 211);
        for x in [373, 603] {
            for y in [75, 230] {
                c.t(x, y, 15, 14, "+")
            }
        }
        c.button(375, 254, 232, 36, "Пример уведомления", "sample", 0);
        c.fill(24, 313, 592, 1, 75);
        c.t(26, 333, 270, 14, "АНИМАЦИЯ");
        for (i, (text, id)) in [
            ("Оригинал", "art0"),
            ("Звёзды", "art1"),
            ("Моя GIF", "art2"),
            ("Скрыть", "art3"),
        ]
        .iter()
        .enumerate()
        {
            c.button(
                24 + 119 * i as i32,
                365,
                111,
                36,
                text,
                id,
                if self.look.art == i { 1 } else { 0 },
            )
        }
        c.button(500, 365, 115, 36, "Загрузить…", "gif", 0);
        c.label(
            25,
            410,
            590,
            14,
            "GIF до 12 МБ и 300 кадров. Копия хранится только на этом компьютере.",
        );
        c.button(
            24,
            454,
            274,
            38,
            if self.look.motion {
                "[×]  Плавные эффекты"
            } else {
                "[ ]  Плавные эффекты"
            },
            "motion",
            0,
        );
        c.button(
            312,
            454,
            303,
            38,
            if self.look.compact {
                "[×]  Компактное окно"
            } else {
                "[ ]  Компактное окно"
            },
            "compact",
            0,
        );
        c.button(24, 515, 165, 39, "Сбросить вид", "defaults", 2);
        c.button(426, 515, 189, 39, "Готово", "close", 1);
    }
    fn compact_view(&self, c: &mut Canvas) {
        self.stars(c, 15, 9, 29);
        c.t(53, 14, 154, 16, NAME);
        c.button(214, 7, 111, 36, "Развернуть", "expand", 2);
        c.button(329, 7, 41, 36, "⚙", "settings", 2);
        c.fill(18, 51, 394, 1, 80);
        c.text(18, 63, 172, 40, &self.alt, 255, true, true, 0);
        self.meter(c, 172, 68, 112);
        self.art_at(c, 303, 58, 98);
        c.label(20, 113, 280, 16, grade(&self.data));
        for (i, n) in SERVICES.iter().enumerate() {
            let x = 18 + i as i32 * 134;
            c.fill(x, 151, 126, 60, 17);
            c.t(x + 8, 156, 115, 13, n);
            c.t(x + 8, 178, 115, 18, &unit(med(&self.data[i])));
        }
        c.label(18, 220, 395, 14, &self.status);
        prog(c, 18, 249, 394, self.progress);
        c.button(
            18,
            266,
            188,
            38,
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
            218,
            266,
            194,
            38,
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
    fn style_action(&mut self, h: HWND, id: &str) -> Result<()> {
        match id {
            "settings" => {
                self.page = Settings;
                self.visible = true;
                self.toast = false;
                return Ok(());
            }
            "sample" => {
                self.toast = true;
                self.until = Some(Instant::now() + ms(2500));
                return Ok(());
            }
            "bg0" | "bg1" | "bg2" | "defaults" => {
                self.glass = if id == "defaults" {
                    self.look = Look::default();
                    self.art = Art::load();
                    0
                } else {
                    id[2..].parse()?
                };
                atomic(home().join("glass.txt"), self.glass.to_string())?;
            }
            "opacity+" => self.look.opacity = ((self.look.opacity / 5 + 1) * 5).min(100),
            "opacity-" => self.look.opacity = ((self.look.opacity - 1) / 5 * 5).max(15),
            "blur" => self.look.blur = (self.look.blur + 1) % 3,
            "motion" => self.look.motion = !self.look.motion,
            "compact" => self.look.compact = !self.look.compact,
            "expand" => {
                self.look.compact = false;
                self.page = Main
            }
            "art0" => {
                self.art = Art::load();
                self.look.art = 0;
            }
            "art1" => self.look.art = 1,
            "art3" => self.look.art = 3,
            "gif" | "art2" => {
                let dest = home().join("custom.gif");
                let path = if id == "gif" || !dest.exists() {
                    let Some(p) = filepicker(h, true) else {
                        return Ok(());
                    };
                    p
                } else {
                    dest.clone()
                };
                let (bytes, art) = gif_file(&path)?;
                if path != dest {
                    atomic(dest, bytes)?;
                }
                self.art = art;
                self.look.art = 2;
            }
            _ => return Ok(()),
        }
        self.frame = 0;
        self.look.save()
    }
}
