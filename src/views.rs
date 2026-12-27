impl App {
    fn views(&self, c: &mut Canvas, page: Page) {
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            return self.terminal_tabs(c, page);
        }
        for (i, (label, id, p)) in [
            ("Замеры", "details", Details),
            ("Профили", "history", Table),
            ("Диагностика", "diag", Diag),
        ]
        .into_iter()
        .enumerate()
        {
            c.button(
                24 + 142 * i as i32,
                10,
                130,
                36,
                label,
                id,
                if p == page { 1 } else { 2 },
            )
        }
        c.t(
            592,
            18,
            207,
            13,
            &format!("Активен {}", short(&self.profile.alt)),
        );
        c.fill(24, 55, 864, 1, 80);
    }
    fn details(&self, c: &mut Canvas) {
        self.views(c, Details);
        let (name, s) = self
            .selected
            .and_then(|i| self.rows.get(i))
            .map(|(a, s)| (a, s))
            .unwrap_or((&self.alt, &self.data));
        c.text(
            34,
            65,
            216,
            if name.len() > 18 {
                15
            } else if name.len() > 13 {
                18
            } else {
                26
            },
            name,
            255,
            true,
            true,
            0,
        );
        c.t(
            256,
            71,
            622,
            15,
            &format!(
                "{} / 100   ·   Успех {}   ·   Исх. балл {}   ·   Серий {}",
                val(quality(s)),
                stability(s),
                val(score(s)),
                s[0].len()
            ),
        );
        let headings = ["Сервис", "Успех", "Медиана", "P95", "Джиттер", "Ошибки"];
        for (x, t) in [34, 270, 412, 540, 646, 772].into_iter().zip(headings) {
            c.text(x, 110, 110, 14, t, 190, true, false, 0)
        }
        let mut hint =
            String::from("Наведите на строку, чтобы увидеть все задержки в мс.   ×  Ошибка");
        for (i, v) in s.iter().enumerate() {
            let y = 136 + 30 * i as i32;
            let id = format!("metric{i}");
            let hot = c.hot == id;
            c.fill(
                24,
                y,
                864,
                29,
                if hot {
                    45
                } else if cfg!(feature = "terminal") {
                    if i < 3 {
                        21
                    } else {
                        0
                    }
                } else if i < 3 {
                    23
                } else if i % 2 == 0 {
                    14
                } else {
                    8
                },
            );
            c.target(24, y, 864, 29, &id);
            c.t(34, y + 5, 213, 15, NAMES[i]);
            if v.is_empty() {
                c.text(270, y + 6, 480, 14, "Нет данных", 140, true, false, 0);
                continue;
            }
            let fail = v.iter().filter(|x| **x < 0).count();
            let values = [
                format!("{}/{}", v.len() - fail, v.len()),
                unit(med(v)),
                if v.len() >= 3 {
                    unit(p95(v))
                } else {
                    "—".into()
                },
                unit(delta(v, true)),
                format!("{:.0}%", 100. * fail as f64 / v.len() as f64),
            ];
            for (x, t) in [270, 412, 540, 646, 772].into_iter().zip(values) {
                c.t(x, y + 5, 115, 14, &t)
            }
            if hot {
                hint = format!(
                    "{}   /   {}",
                    NAMES[i],
                    v.iter()
                        .map(|n| if *n < 0 { "×".into() } else { n.to_string() })
                        .collect::<Vec<_>>()
                        .join("   ")
                )
            }
        }
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            c.rule(34, 502, 844);
            c.text(34, 514, 844, 14, &hint, 228, true, false, 0);
            let note = self
                .pool
                .badge(name)
                .map(|s| format!("скрытый пул · {s}"))
                .unwrap_or_else(|| "p95 по успешным запросам · × ошибка".into());
            c.text(34, 562, 575, 14, &note, 183, true, false, 0);
            c.primary(
                676,
                551,
                202,
                38,
                if self.selected.is_some() {
                    "к таблице"
                } else {
                    "к профилю"
                },
                "close",
            );
            return;
        }
        c.t(25, 500, 860, 14, &hint);
        if let Some(badge) = self.pool.badge(name) {
            c.t(
                25,
                559,
                640,
                14,
                &format!("hidden pool  /  {badge}  ·  последний подбор"),
            );
        }
        c.label(
            25,
            526,
            856,
            14,
            "P95 по успешным запросам. Близкие лидеры проходят два раунда по 10 серий.",
        );
        c.button(
            681,
            550,
            207,
            38,
            if self.selected.is_some() {
                "К таблице"
            } else {
                "К профилю"
            },
            "close",
            0,
        );
    }
    fn diagnostic(&self, c: &mut Canvas) {
        self.views(c, Diag);
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            c.text(
                34,
                72,
                690,
                21,
                "проверка соединения",
                c.accent,
                true,
                true,
                0,
            );
            c.text(
                34,
                102,
                844,
                14,
                "код http  /  tls, мс  /  весь запрос, мс",
                203,
                true,
                false,
                0,
            );
            c.rule(34, 380, 844);
            c.rule(34, 537, 844);
        } else {
            c.text(24, 73, 675, 22, "Проверка соединения", 255, false, true, 0);
        }
        #[cfg(not(feature = "terminal"))]
        c.text(24, 73, 675, 22, "Проверка соединения", 255, false, true, 0);
        if !cfg!(feature = "terminal") {
            c.label(24,100,864,14,"Код HTTP · от начала до завершения TLS / весь HTTPS-запрос. Время в мс, без запуска curl.");
        }
        for (x, h) in [(34, "Узел"), (350, "TLS 1.2"), (616, "TLS 1.3")] {
            c.t(x, 134, 240, 15, h)
        }
        for (i, (host, _)) in diagnostics::HOSTS.iter().enumerate() {
            let y = 160 + 35 * i as i32;
            c.fill(24, y, 864, 34, if i % 2 == 0 { 18 } else { 10 });
            c.t(34, y + 8, 260, 15, host);
            for (j, x) in [350, 616].into_iter().enumerate() {
                c.t(
                    x,
                    y + 8,
                    226,
                    15,
                    self.diag.tls.get(i).map(|p| p[j].as_str()).unwrap_or("—"),
                )
            }
        }
        c.t(
            26,
            389,
            795,
            16,
            &format!(
                "Cloudflare   /   Загрузка 64 КиБ     {}",
                self.diag.transfer
            ),
        );
        for (i, ip) in diagnostics::IP.iter().enumerate() {
            let x = 26 + 216 * i as i32;
            c.t(x, 427, 190, 14, ip);
            c.t(
                x,
                452,
                185,
                18,
                self.diag.ping.get(i).map(String::as_str).unwrap_or("—"),
            )
        }
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            c.text(
                34,
                482,
                844,
                14,
                "icmp до dns-серверов · прочерк означает отсутствие ответа",
                180,
                true,
                false,
                0,
            );
            c.text(
                34,
                507,
                844,
                14,
                "http 404 · сервер ответил, ресурс не найден",
                180,
                true,
                false,
                0,
            );
            c.t(34, 562, 540, 14, "проверка не меняет профиль");
            c.primary(
                631,
                551,
                247,
                38,
                if self.probing.is_some() {
                    "проверяю…"
                } else {
                    "запустить диагностику"
                },
                if self.probing.is_none() {
                    "diagnose"
                } else {
                    ""
                },
            );
            return;
        }
        c.label(26,488,864,14,"ICMP до DNS-серверов. Нет ответа — возможна фильтрация. Эти данные не влияют на выбор профиля.");
        c.label(
            26,
            515,
            864,
            14,
            "HTTP 404 означает, что сервер ответил, но ресурс не найден. Это не ошибка TLS.",
        );
        c.button(
            631,
            550,
            257,
            38,
            if self.probing.is_some() {
                "Проверяю…"
            } else {
                "Запустить диагностику"
            },
            if self.probing.is_some() {
                ""
            } else {
                "diagnose"
            },
            1,
        );
    }
}
