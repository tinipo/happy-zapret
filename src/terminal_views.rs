impl App {
    fn terminal_setup(&self, c: &mut Canvas) {
        self.brand(c, Setup);
        c.text((408, 18, 320, 16), "установка", 238, true, true, 0);
        let busy = self.work.is_some();
        let done = self.installed;
        let editable = !busy && !done;
        let (title, verb) = match self.setup_version.as_deref() {
            _ if done => ("готово к запуску", "запустить и проверить"),
            None => ("установить happy zapret", "установить"),
            Some(v) if newer(VERSION, v) => ("обновить happy zapret", "обновить"),
            Some(_) => ("восстановить happy zapret", "восстановить"),
        };
        c.text((34, 91, 480, 30), title, 255, true, true, 0);
        let subtitle = if done {
            [
                "нажмите «запустить и проверить» внизу.",
                "позже откройте happy zapret с рабочего стола",
                "или из меню «пуск».",
            ]
        } else {
            [
                "приложение проверит связь с сервисами",
                "и поможет подобрать профиль — набор настроек",
                "для вашего соединения.",
            ]
        };
        for (y, line) in [144, 169, 194].into_iter().zip(subtitle) {
            c.text((34, y, 474, 15), line, 224, true, false, 0);
        }
        self.paint_slot(c, Setup);
        c.rule(34, 240, 844);
        if done {
            c.text((34, 257, 844, 16), "первая проверка", c.accent, true, true, 0);
            c.t(34, 288, 844, 15, "приложение проверит связь. при повторном сбое начнётся подбор профиля.");
            c.t(34, 314, 844, 15, "во время подбора связь может прерываться. лучше дождаться конца звонка или игры.");
            c.rule(34, 354, 844);
            let startup = if self.auto {
                "при входе в windows приложение запустится само и проверит связь."
            } else {
                "автозапуск выключен. после входа в windows запустите приложение с ярлыка."
            };
            c.t(34, 373, 844, 15, startup);
            c.t(34, 403, 844, 15, "для управления нажмите правой кнопкой на значок happy zapret рядом с часами.");
            if self.setup_proxy {
                c.t(34, 433, 844, 15, "если откроется окно tgwsproxy, завершите в нём настройку прокси для telegram.");
            }
        } else {
            let (label, hint) = if self.choice.is_empty() {
                ("скачать zapret 2.0.0 с github", "для первой установки можно оставить этот вариант. понадобится интернет.")
            } else if same(Path::new(&self.choice), &self.profile.root) {
                ("текущая папка zapret", "сохраним рабочую папку и выбранный профиль.")
            } else {
                ("взять копию из папки", "исходные файлы останутся на месте. выбирайте только проверенные сборки.")
            };
            c.text((34, 253, 676, 14), "откуда взять zapret", 194, true, false, 0);
            c.text((34, 279, 676, 15), label, c.accent, true, true, 0);
            if self.choice.is_empty() {
                c.text((34, 307, 676, 14), hint, 230, true, false, 0);
            } else {
                // Keep both the drive and the last folder visible on long paths.
                let path = self.choice.as_str();
                let shortened;
                let path = if let (Some(_), Some((head, _)), Some((tail, _))) = (
                    path.chars().nth(74), path.char_indices().nth(25), path.char_indices().rev().nth(44)
                ) {
                    shortened = format!("{}…{}", &path[..head], &path[tail..]);
                    &shortened
                } else {
                    path
                };
                c.text((34, 307, 676, 14), path, 230, true, false, 0);
            }
            if editable {
                c.button((726, 277, 152, 40), "изменить…", "folders", 0);
            }
            c.rule(34, 344, 844);
            let auto = if editable { "auto" } else { "" };
            c.link_text((34, 365, 402, 40), &checked(self.auto, "запуск при входе в windows"), auto, 0);
            c.target(34, 365, 402, 40, auto);
            c.text((36, 402, 400, 14), "автоматически проверять связь при входе", 202, true, false, 0);
            if self.setup_proxy {
                c.t(464, 375, 414, 14, "прокси для telegram уже есть");
                c.text((464, 402, 414, 14), "повторная загрузка не нужна", 202, true, false, 0);
            } else {
                let proxy = if editable { "proxy" } else { "" };
                c.link_text((462, 365, 416, 40), &checked(self.tg, "прокси для telegram"), proxy, 0);
                c.target(462, 365, 416, 40, proxy);
                c.text((464, 402, 414, 14), "скачать tgwsproxy · по желанию", 202, true, false, 0);
            }
            if !self.choice.is_empty() {
                c.text((34, 437, 844, 14), hint, 223, true, false, 0);
            }
        }
        let status = if done && self.tg && !self.setup_proxy {
            "приложение готово. загрузить прокси для telegram не удалось."
        } else if done {
            "установка завершена"
        } else if self.progress == 0 {
            "windows запросит права администратора для настройки системных задач."
        } else {
            self.status.as_str()
        };
        let status = status.lines().next().unwrap_or_default();
        let shortened;
        let status = if let Some((end, _)) = status.char_indices().nth(72) {
            shortened = format!("{}…", &status[..end]);
            &shortened
        } else {
            status
        };
        c.text((34, 467, 688, 15), status, 240, true, false, 0);
        if self.progress < 0 {
            c.link(726, 456, 152, 38, "[ подробнее ]", "error-more");
        }
        prog(c, 34, 501, 844, self.progress);
        c.rule(34, 536, 844);
        let tip = if busy {
            "дождитесь завершения установки"
        } else if self.progress < 0 {
            "откройте «подробнее» и повторите попытку"
        } else {
            "tab — выбрать действие   enter — выполнить"
        };
        c.text((34, 561, 530, 14), tip, 204, true, false, 0);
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
                    (x, 18, w, 15),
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
        c.text((588, 18, 204, 14), title, 209, true, false, 2);
        c.rule(34, 57, 844);
    }
    fn terminal_folders(&self, c: &mut Canvas) {
        self.brand(c, Folders);
        c.text((408, 18, 340, 16), "папка zapret", 245, true, true, 0);
        c.text(
            (34, 82, 844, 15),
            "выберите сборку или укажите папку вручную",
            216,
            true,
            false,
            0,
        );
        if self.dirs.is_empty() {
            c.t(34, 145, 844, 15, "[ — ]  локальные сборки не найдены");
        }
        let rows = self.dirs.iter().enumerate().skip(self.offset);
        for (y, (i, p)) in (120i32..504).step_by(48).zip(rows) {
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
                (46, y.saturating_add(11), 54, 14),
                if current { "[×]" } else { "[ ]" },
                c.accent,
                true,
                false,
                0,
            );
            c.text(
                (100, y.saturating_add(11), 755, 15),
                &p.display().to_string(),
                244,
                true,
                false,
                0,
            );
            c.target(34, y, 844, 44, &id);
            c.fill(34, y.saturating_add(45), 844, 1, 39);
        }
        c.rule(34, 525, 844);
        c.primary(34, 545, 198, 40, "обзор…", "browse");
        if self.setup {
            c.button((248, 545, 216, 40), "скачать с github", "download", 0);
        }
        if self.dirs.len() > 8 {
            c.t(
                if self.setup { 478 } else { 270 },
                556,
                if self.setup { 110 } else { 312 },
                14,
                &format!(
                    "{}–{} из {}",
                    self.offset.saturating_add(1),
                    self.offset.saturating_add(8).min(self.dirs.len()),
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
                if self.offset.saturating_add(8) < self.dirs.len() {
                    "folder-down"
                } else {
                    ""
                },
            );
        }
        c.link(746, 546, 132, 38, "[ назад ]", "close")
    }
}

#[test]
fn setup_guide_handles_download_folder_busy_failure_and_completion() {
    let mut a = App::new(false);
    a.setup = true;
    a.page = Setup;
    a.terminal.enabled = true;
    a.terminal.color = WHITE;
    a.look = Look::default();
    a.look.art = 1;
    a.art = None;
    a.profile.root = P::from(r"C:\example\working-copy");
    let capture = env::var_os("HZ_SCREEN_TEST").is_some();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        let mut check = |a: &App, stage: &str, enabled: &[&str]| {
            a.render(&mut c, Setup);
            assert!(c.clipped.is_empty(), "{stage} {scale} {:?}", c.clipped);
            for id in ["install", "auto", "proxy", "folders", "error-more"] {
                let hit = c.hits.iter().find(|(_, key)| key == id);
                assert_eq!(hit.is_some(), enabled.contains(&id), "{stage} {id}");
                if let Some((r, _)) = hit {
                    assert_eq!(c.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2), id);
                }
            }
            if scale == 1. && capture {
                fs::create_dir_all("target/ui-review").unwrap();
                c.terminal_capture(&format!("ui-review/setup-{stage}"));
            }
        };
        a.setup_version = None;
        a.choice.clear();
        a.progress = 0;
        a.installed = false;
        a.auto = true;
        a.tg = true;
        a.setup_proxy = false;
        let all = ["install", "auto", "proxy", "folders"];
        check(&a, "download", &all);
        a.choice = format!(r"C:\{}\zapret", "длинная папка\\".repeat(10));
        check(&a, "import", &all);
        a.setup_version = Some("1.0.0".into());
        a.choice = a.profile.root.display().to_string();
        a.setup_proxy = true;
        check(&a, "update", &["install", "auto", "folders"]);
        a.setup_version = Some(VERSION.into());
        a.work = Some(thread::spawn(|| Ok(())));
        a.progress = 40;
        a.status = "настраиваю приложение и задачи windows…".into();
        check(&a, "busy", &[]);
        a.work.take().unwrap().join().unwrap().unwrap();
        a.progress = -1;
        a.status = "ошибка копирования ".repeat(10);
        check(&a, "error", &["install", "auto", "folders", "error-more"]);
        a.progress = 100;
        a.installed = true;
        check(&a, "ready", &["install"]);
        a.auto = false;
        a.setup_proxy = false;
        check(&a, "proxy-failed", &["install"]);
    }
}
