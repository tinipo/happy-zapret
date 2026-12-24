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
                if self.look.motion { self.art_time } else { 0.0 },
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
    fn settings_art(&self,c:&mut Canvas){
        if self.look.art == 0 {
            self.art_at(c, 591, 73, 204)
        } else {
            self.art_at(c, 597, 76, 192)
        }
    }
    fn appearance(&self, c: &mut Canvas) {
        c.icon(22, 9, 32);
        c.t(65, 17, 300, 17, "ОФОРМЛЕНИЕ");
        c.fill(24, 56, 864, 1, 80);
        c.text(25, 68, 412, 24, "Внешний вид", 255, false, true, 0);
        c.label(26, 112, 462, 14, "Общие настройки окна и уведомления");
        for (i, s) in ["Блюр", "Стекло", "Тёмный"].iter().enumerate() {
            c.button(
                25 + 152 * i as i32,
                151,
                141,
                40,
                s,
                &format!("bg{i}"),
                if self.glass == i { 1 } else { 0 },
            );
        }
        c.label(26, 219, 165, 16, "Прозрачность");
        let enabled = self.glass != 2;
        c.button(
            321,
            212,
            36,
            32,
            "−",
            if enabled { "opacity+" } else { "" },
            0,
        );
        c.text(
            359,
            218,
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
            434,
            212,
            36,
            32,
            "+",
            if enabled { "opacity-" } else { "" },
            0,
        );
        c.label(26, 271, 190, 16, "Размытие");
        c.button(
            253,
            263,
            217,
            36,
            if self.glass != 0 {
                "Выкл."
            } else {
                ["Выкл.", "Обычное", "Акрил"][self.look.blur]
            },
            if self.glass == 0 { "blur" } else { "" },
            0,
        );
        self.settings_art(c);
        for x in [556, 816] {
            for y in [59, 234] {
                c.t(x, y, 15, 14, "+")
            }
        }
        c.button(498, 263, 390, 36, "Пример уведомления", "sample", 0);
        c.fill(24, 321, 864, 1, 75);
        c.t(26, 339, 270, 14, "АНИМАЦИЯ");
        for (i, (text, id)) in [
            ("Pursuer", "art0"),
            ("Звёзды", "art1"),
            ("Маска", "art2"),
            ("Скрыть", "art3"),
        ]
        .iter()
        .enumerate()
        {
            c.button(
                24 + 219 * i as i32,
                371,
                207,
                36,
                text,
                id,
                if self.look.art == i { 1 } else { 0 },
            )
        }
        c.button(
            24,
            420,
            864,
            40,
            if self.auto_update {
                "[×]  Автообновление при открытии окна"
            } else {
                "[ ]  Автообновление при открытии окна"
            },
            "auto_update",
            0,
        );
        c.button(
            24,
            472,
            426,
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
            462,
            472,
            426,
            38,
            if self.look.compact {
                "[×]  Компактное окно"
            } else {
                "[ ]  Компактное окно"
            },
            "compact",
            0,
        );
        c.button(24, 548, 165, 39, "Сбросить вид", "defaults", 2);
        c.button(699, 548, 189, 39, "Готово", "close", 1);
    }
    fn compact_view(&self, c: &mut Canvas) {
        self.stars(c, 15, 9, 29);
        c.t(50, 14, 115, 15, NAME);
        c.button(166, 7, 110, 36, "Развернуть", "expand", 2);
        c.button(278, 7, 40, 36, "⚙", "settings", 2);
        c.fill(18, 51, 394, 1, 80);
        self.profile_title(c, 18, 63, 149, 40);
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
    fn style_action(&mut self, id: &str) -> Result<()> {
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
                    self.art = Some(Art::load());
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
