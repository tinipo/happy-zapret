impl App {
    fn terminal_setup(&self, c: &mut Canvas) {
        self.brand(c, Setup);
        c.text(408, 18, 320, 16, "установка", 238, true, true, 0);
        let busy = self.work.is_some();
        let installed = exe().is_file();
        let verb = if self.installed {
            "открыть happy zapret"
        } else if !installed {
            "установить"
        } else if newer(VERSION, &filever(&exe())) {
            "обновить"
        } else {
            "восстановить"
        };
        let title = if self.installed {
            "всё готово".to_string()
        } else {
            format!("{verb} happy zapret")
        };
        c.text(34, 96, 480, 30, &title, 255, true, true, 0);
        let subtitle = if self.installed {
            ["ярлыки добавлены на рабочий стол", "и в меню «пуск»"]
        } else if installed {
            ["оставьте текущую папку zapret,", "чтобы сохранить профиль"]
        } else {
            ["проверка соединения, подбор профиля", "и запуск из трея"]
        };
        for (i, line) in subtitle.iter().enumerate() {
            c.text(34, 156 + i as i32 * 23, 474, 15, line, 202, true, false, 0);
        }
        self.paint_slot(c, Setup);
        c.rule(34, 240, 844);
        c.t(34, 266, 600, 15, "источник zapret");
        let source = if self.choice.is_empty() {
            "скачать zapret 2.0.0 с github"
        } else {
            &self.choice
        };
        c.text(34, 297, 676, 15, source, 244, true, false, 0);
        if !busy && !self.installed {
            c.button(726, 277, 152, 40, "изменить…", "folders", 0);
        }
        c.rule(34, 344, 844);
        let editable = !busy && !self.installed;
        c.link_text(
            34,
            365,
            402,
            40,
            &checked(self.auto, "запуск при входе в windows"),
            if editable { "auto" } else { "" },
            0,
        );
        if editable {
            c.target(34, 365, 402, 40, "auto");
        }
        let proxy = tgpath().is_file();
        let tg = if proxy {
            "[x] tgwsproxy установлен".into()
        } else {
            checked(self.tg, "установить tgwsproxy")
        };
        c.link_text(
            462,
            365,
            416,
            40,
            &tg,
            if editable && !proxy { "proxy" } else { "" },
            0,
        );
        if editable && !proxy {
            c.target(462, 365, 416, 40, "proxy");
        }
        if !self.installed {
            c.text(
                34,
                418,
                844,
                14,
                "windows запросит права администратора для установки и настройки задач",
                192,
                true,
                false,
                0,
            );
        }
        let status = if self.progress == 0 {
            "готово к установке"
        } else {
            &self.status
        };
        c.text(34, 465, 688, 15, status, 232, true, false, 0);
        if self.progress < 0 {
            c.link(726, 456, 152, 38, "[ подробнее ]", "error-more");
        }
        prog(c, 34, 501, 844, self.progress);
        c.rule(34, 536, 844);
        c.t(34, 561, 194, 14, "windows x64");
        c.primary(
            580,
            551,
            298,
            42,
            if busy { "установка…" } else { verb },
            if busy { "" } else { "install" },
        );
    }

    fn terminal_tabs(&self, c: &mut Canvas, page: Page) {
        c.icon(34, 16, 26);
        for (x, w, label, id, p) in [
            (70, 98, "замеры", "details", Details),
            (174, 112, "профили", "history", Table),
            (291, 148, "диагностика", "diag", Diag),
        ] {
            if page == p {
                c.text(
                    x,
                    18,
                    w,
                    15,
                    &format!("[ {label} ]"),
                    c.accent,
                    true,
                    true,
                    1,
                );
                c.target(x, 10, w, 38, id);
            } else {
                c.link(x, 10, w, 38, label, id);
            }
        }
        let title = if self.terminal.stopped {
            "остановлен"
        } else if self.terminal.unknown {
            "неизвестно"
        } else {
            short(&self.profile.alt)
        };
        c.text(588, 18, 204, 14, title, 209, true, false, 2);
        c.rule(34, 57, 844);
    }
    fn terminal_folders(&self, c: &mut Canvas) {
        self.brand(c, Folders);
        c.text(408, 18, 340, 16, "папка zapret", 245, true, true, 0);
        c.text(
            34,
            82,
            844,
            15,
            "выберите сборку или укажите папку вручную",
            216,
            true,
            false,
            0,
        );
        if self.dirs.is_empty() {
            c.t(34, 145, 844, 15, "[ — ]  локальные сборки не найдены");
        }
        for (i, p) in self.dirs.iter().enumerate().skip(self.offset).take(8) {
            let y = 120 + 48 * (i - self.offset) as i32;
            let id = format!("dir{i}");
            let current = if self.setup {
                !self.choice.is_empty() && same(p, Path::new(&self.choice))
            } else {
                same(p, &self.profile.root)
            };
            if c.hot == id {
                c.fill(34, y, 844, 44, 28)
            }
            c.text(
                46,
                y + 11,
                54,
                14,
                if current { "[×]" } else { "[ ]" },
                c.accent,
                true,
                false,
                0,
            );
            c.text(
                100,
                y + 11,
                755,
                15,
                &p.display().to_string(),
                244,
                true,
                false,
                0,
            );
            c.target(34, y, 844, 44, &id);
            c.fill(34, y + 45, 844, 1, 39);
        }
        c.rule(34, 525, 844);
        c.primary(34, 545, 198, 40, "обзор…", "browse");
        if self.setup {
            c.button(248, 545, 216, 40, "скачать с github", "download", 0);
        }
        if self.dirs.len() > 8 {
            c.t(
                if self.setup { 478 } else { 270 },
                556,
                if self.setup { 110 } else { 312 },
                14,
                &format!(
                    "{}–{} из {}",
                    self.offset + 1,
                    (self.offset + 8).min(self.dirs.len()),
                    self.dirs.len()
                ),
            );
            c.link(
                590,
                546,
                60,
                38,
                "[↑]",
                if self.offset > 0 { "folder-up" } else { "" },
            );
            c.link(
                655,
                546,
                60,
                38,
                "[↓]",
                if self.offset + 8 < self.dirs.len() {
                    "folder-down"
                } else {
                    ""
                },
            );
        }
        c.link(746, 546, 132, 38, "[ назад ]", "close")
    }
}
