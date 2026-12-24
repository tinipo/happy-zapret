impl App {
    fn views(&self, c: &mut Canvas, page: Page) {
        for (i, (label, id, p)) in [
            ("Замеры", "details", Details),
            ("Профили", "history", Table),
            ("Диагностика", "diag", Diag),
        ]
        .into_iter()
        .enumerate()
        {
            c.button(
                23 + 148 * i as i32,
                11,
                138,
                36,
                label,
                id,
                if p == page { 1 } else { 2 },
            )
        }
        c.t(
            596,
            20,
            204,
            13,
            &format!("Активен {}", short(&self.profile.alt)),
        );
        c.fill(24, 56, 802, 1, 80);
    }
    fn details(&self, c: &mut Canvas) {
        self.views(c, Details);
        let (name, s) = self
            .selected
            .and_then(|i| self.rows.get(i))
            .map(|(a, s)| (a, s))
            .unwrap_or((&self.alt, &self.data));
        c.text(
            25,
            75,
            226,
            if name.len() > 13 { 18 } else { 26 },
            name,
            255,
            true,
            true,
            0,
        );
        c.t(
            256,
            81,
            572,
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
        for (x, t) in [34, 252, 385, 510, 612, 736].into_iter().zip(headings) {
            c.text(x, 126, 126, 14, t, 190, true, false, 0)
        }
        let mut hint =
            String::from("Наведите на строку, чтобы увидеть все задержки в мс.   ×  Ошибка");
        for (i, v) in s.iter().enumerate() {
            let y = 156 + 33 * i as i32;
            let id = format!("metric{i}");
            let hot = c.hot == id;
            c.fill(
                24,
                y,
                801,
                32,
                if hot {
                    45
                } else if i < 3 {
                    23
                } else if i % 2 == 0 {
                    14
                } else {
                    8
                },
            );
            c.target(24, y, 801, 32, &id);
            c.t(34, y + 5, 213, 15, NAMES[i]);
            if v.is_empty() {
                c.text(252, y + 6, 480, 14, "Нет данных", 140, true, false, 0);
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
            for (x, t) in [252, 385, 510, 612, 736].into_iter().zip(values) {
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
        c.t(25, 563, 797, 14, &hint);
        c.label(25,596,800,14,"При 3–10 замерах P95 равен худшей успешной задержке. Дополнительные адреса проверяются один раз.");
        c.button(
            632,
            626,
            193,
            35,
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
        c.text(24, 73, 675, 22, "Проверка соединения", 255, false, true, 0);
        c.label(24,108,801,14,"Код HTTP · от начала до завершения TLS / весь HTTPS-запрос. Время в мс, без запуска curl.");
        for (x, h) in [(34, "Узел"), (325, "TLS 1.2"), (580, "TLS 1.3")] {
            c.t(x, 150, 240, 15, h)
        }
        for (i, (host, _)) in diagnostics::HOSTS.iter().enumerate() {
            let y = 180 + 38 * i as i32;
            c.fill(24, y, 801, 37, if i % 2 == 0 { 18 } else { 10 });
            c.t(34, y + 8, 260, 15, host);
            for (j, x) in [325, 580].into_iter().enumerate() {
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
            429,
            795,
            16,
            &format!(
                "Cloudflare   /   Загрузка 64 КиБ     {}",
                self.diag.transfer
            ),
        );
        for (i, ip) in diagnostics::IP.iter().enumerate() {
            let x = 26 + 200 * i as i32;
            c.t(x, 481, 190, 14, ip);
            c.t(
                x,
                506,
                185,
                18,
                self.diag.ping.get(i).map(String::as_str).unwrap_or("—"),
            )
        }
        c.label(26,557,798,14,"ICMP до DNS-серверов. Нет ответа — возможна фильтрация. Эти данные не влияют на выбор профиля.");
        c.label(
            26,
            583,
            798,
            14,
            "HTTP 404 означает, что сервер ответил, но ресурс не найден. Это не ошибка TLS.",
        );
        c.button(
            567,
            617,
            257,
            39,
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
