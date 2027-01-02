impl App {
    fn report_recording(&self) -> bool {
        #[cfg(feature = "motion-preview")]
        if MOTION_PREVIEW {
            return self.preview.recording;
        }
        support::enabled()
    }
    fn report_page(&self, c: &mut Canvas) {
        self.brand(c, Support);
        c.text((408, 18, 330, 16), "отчёт о работе", 238, true, true, 0);
        let recording = self.report_recording();
        let failed = support::failed();
        let armed = self.terminal.clear_armed.is_some_and(|t| t.elapsed() < ms(8000));
        let (label, note) = if failed {
            ("ошибка записи", "часть событий могла пропасть. проверьте место на диске и включите запись заново.")
        } else if recording {
            ("идёт запись", "запись продолжится после перезапуска, пока вы её не остановите.")
        } else {
            ("запись выключена", "если связь с сервисом пропадает, отчёт поможет разобраться в причине.")
        };
        c.text((34, 91, 590, 27), label, c.accent, true, true, 0);
        c.primary(
            650,
            86,
            228,
            42,
            if recording { "остановить запись" } else { "включить запись" },
            "support-toggle",
        );
        c.t(34, 134, 844, 15, note);
        c.text((34, 160, 844, 14), "отчёт остаётся на компьютере. приложение никуда его не отправляет.", 213, true, false, 0);
        c.rule(34, 195, 844);
        let steps = [
            ("1  записать", "включите запись и повторите действие, при котором возникла проблема."),
            ("2  проверить", "вернитесь сюда, остановите запись и откройте отчёт в блокноте."),
            ("3  поделиться", "сохраните копию. другу можно отправить файл .txt из «загрузок»."),
        ];
        for (i, (key, value)) in steps.into_iter().enumerate() {
            let y = 211 + i as i32 * 33;
            c.text((34, y, 165, 15), key, c.accent, true, true, 0);
            c.t(210, y, 668, 15, value);
        }
        c.text((34, 321, 844, 14), "в отчёте — время, версия, профиль, проверки, задержки, ошибки и смена активного окна.", 210, true, false, 0);
        c.text((34, 347, 844, 14), "имена, ip-адреса, пути и чат не записываем. после 512 киб удаляем старые записи.", 210, true, false, 0);
        c.rule(34, 386, 844);
        #[cfg(feature = "motion-preview")]
        let session = if MOTION_PREVIEW { self.preview.session } else { support::game::active() };
        #[cfg(not(feature = "motion-preview"))]
        let session = support::game::active();
        let (game, hint) = if session {
            ("завершить сбор cs2", "после выхода с сервера завершите сбор. игра останется открытой.")
        } else if recording {
            ("запустить cs2 в steam", "сначала закройте игру. запуск с -condebug для сбора данных до 4 ч.")
        } else {
            ("как добавить cs2", "по желанию можно добавить пинг и потери пакетов из cs2.")
        };
        c.button((34, 401, 224, 42), game, "support-cs2", 0);
        c.text((272, 401, 604, 14), hint, 234, true, false, 0);
        c.text((272, 423, 604, 14), "не отправляйте console.log игры — в нём может быть чат.", 215, true, false, 0);
        c.button((34, 460, 224, 42), "открыть в блокноте ↗", "support-view", 0);
        c.button((272, 460, 309, 42), "сохранить копию в «загрузки»", "support-save", 0);
        c.link(
            600,
            460,
            278,
            42,
            if armed {
                "[ подтвердить удаление ]"
            } else if recording {
                "остановить и удалить отчёт"
            } else {
                "удалить отчёт"
            },
            "support-clear",
        );
        let saved;
        let text = if armed {
            "нажмите ещё раз в течение 8 секунд. копии в «загрузках» и журнал игры останутся."
        } else if let Some(name) = self.terminal.report_status.strip_prefix("загрузки · ") {
            saved = format!("копия сохранена в «загрузки» · {name}");
            &saved
        } else if self.terminal.report_status.is_empty() {
            "перед отправкой проверьте содержимое файла. сообщите другу, когда произошёл сбой."
        } else {
            &self.terminal.report_status
        };
        c.text((34, 519, 844, 14), text, c.accent, true, false, 0);
        c.rule(34, 554, 844);
        let (path,back)=match self.terminal.controls.back_report {
            Some(Main|Compact)=>("главная  /  отчёт о работе","[ на главную ]"),
            Some(Monitor)=>("мониторинг  /  отчёт о работе","[ к мониторингу ]"),
            Some(Settings)|None=>("настройки  /  отчёт о работе","[ к настройкам ]"),
            _=>("отчёт о работе","[ назад ]")
        };
        c.text((34, 569, 655, 14), path, 200, true, false, 0);
        c.link(694, 560, 184, 39, back, "close");
    }
    fn report_action(&mut self, id: &str) -> Result<()> {
        let armed = self
            .terminal
            .clear_armed
            .take()
            .is_some_and(|t| t.elapsed() < ms(8000));
        match id {
            "support-open" => {
                self.page = Support;
                self.terminal.report_status.clear();
                support::game::poll();
                self.record_state();
            }
            "support-cs2" => {
                self.terminal.report_status = if !support::enabled() {
                    "закройте игру, включите запись и нажмите «запустить cs2 в steam». сбор длится до 4 часов.".into()
                } else if support::game::active() {
                    support::game::poll();
                    support::game::stop()?;
                    "сбор данных cs2 завершён. можно остановить запись отчёта и сохранить копию.".into()
                } else {
                    support::game::start()?;
                    self.record_state();
                    "запрос отправлен в steam. после выхода с сервера вернитесь сюда и завершите сбор.".into()
                };
            }
            "support-toggle" => {
                support::game::poll();
                support::set(!support::enabled())?;
                self.record_state();
                self.terminal.report_status = if support::enabled() {
                    "повторите действие, при котором возникла проблема, затем вернитесь в «отчёт о работе»."
                } else {
                    "запись остановлена. проверьте отчёт в блокноте, затем сохраните копию в «загрузки»."
                }
                .into();
            }
            "support-view" | "support-save" => {
                support::game::poll();
                if !support::path().is_file() {
                    self.terminal.report_status =
                        "пока нет данных · сначала включите запись".into();
                    return Ok(());
                }
                self.record_state();
                if id == "support-save" {
                    let name = support::save_copy()?;
                    self.terminal.report_status = format!("загрузки · {name}");
                } else {
                    Command::new(sys("notepad.exe"))
                        .arg(support::path())
                        .spawn()?;
                    self.terminal.report_status =
                        "в блокноте открыт исходный отчёт. для отправки сохраните копию кнопкой выше.".into();
                }
            }
            "support-clear" if !armed => self.terminal.clear_armed = Some(Instant::now()),
            "support-clear" => {
                support::clear()?;
                self.terminal.report_status =
                    "запись выключена. локальный отчёт удалён, копии в «загрузках» остались.".into();
            }
            "close" => self.page = Settings,
            _ => {}
        }
        Ok(())
    }
}

#[test]
#[ignore = "run alone, changes the process-wide report flag in a temporary directory"]
fn report_opt_in_end_to_end() -> Result<()> {
    let dir = support::home();
    fs::create_dir(&dir)?;
    let mut a = App::new(false);
    a.start_terminal();
    a.profile.alt = "general (ALT7)".into();
    a.search.enabled = true;
    a.search.auto = false;
    a.page = Settings;
    a.act(null_mut(), "support-open")?;
    support::event("disabled");
    assert!(!support::enabled() && !support::path().exists());
    a.act(null_mut(), "support-cs2")?;
    assert!(a.terminal.report_status.contains("включите запись"));
    a.act(null_mut(), "support-save")?;
    assert!(a.terminal.report_status.contains("нет данных"));
    assert!(!support::enabled() && !support::path().exists());
    a.act(null_mut(), "support-toggle")?;
    assert!(support::enabled());
    let mut c = Canvas::new(912, 608);
    a.render(&mut c, Support);
    assert!(c.clipped.is_empty());
    fs::create_dir_all("target")?;
    c.terminal_capture("support-on");
    support::init();
    assert!(support::enabled());
    let mut series = Series::default();
    series[0] = vec![250, 300];
    series[1] = vec![-1, -1];
    series[2] = vec![52, 50];
    series[5] = vec![-1];
    support::job("watch");
    support::samples("повтор", "general (ALT7)", &series);
    a.watch_message("100\nзамена готова · ALT9\n");
    support::toast(true, false, false);
    a.search.auto = true;
    a.watch_message("100\nнайдена замена · ALT9\n");
    a.watch_message("-1\nошибка восстановления C:\\Users\\private 192.0.2.1 https://example.com\n");
    assert!(a.watch_failed);
    support::outcome("watch", !a.watch_failed, ms(123));
    a.act(null_mut(), "support-toggle")?;
    support::init();
    assert!(!support::enabled());
    let data = read(support::path());
    support::event("disabled");
    assert_eq!(data, read(support::path()));
    for known in [
        "discord=ошибка(0/2)",
        "discord-gateway=ошибка",
        "предложение на 8,5 с · ALT9",
        "автозамена · ALT9",
        "не удалось вернуть профиль",
        "сбой · 123 мс",
        "фокус_приложения=0",
    ] {
        assert!(data.contains(known), "{known}");
    }
    for forbidden in [
        "disabled",
        "private",
        "192.0.2.1",
        "https:",
        "example.com",
        "C:\\",
    ] {
        assert!(!data.contains(forbidden));
    }
    a.act(null_mut(), "support-save")?;
    a.render(&mut c, Support);
    assert!(c.clipped.is_empty(), "{:?}", c.clipped);
    let copy = dir.join(
        a.terminal
            .report_status
            .strip_prefix("загрузки · ")
            .unwrap(),
    );
    a.act(null_mut(), "support-clear")?;
    assert!(support::path().exists());
    a.terminal.clear_armed = Some(Instant::now() - ms(8001));
    a.act(null_mut(), "support-clear")?;
    assert!(support::path().exists());
    a.act(null_mut(), "support-clear")?;
    assert!(!support::path().exists() && !support::enabled());
    assert_eq!(read(copy), data);
    fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn report_controls_and_text_fit_without_changing_user_preferences() {
    let mut a = App::new(false);
    a.start_terminal();
    a.page = Settings;
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        a.render(&mut c, Settings);
        assert!(c.hits.iter().any(|(_, id)| id == "support-open"));
        a.act(null_mut(), "support-open").unwrap();
        assert!(a.page == Support);
        for armed in [false, true] {
            if armed {
                a.act(null_mut(), "support-clear").unwrap();
            }
            c.clipped.clear();
            a.render(&mut c, Support);
            assert!(c.clipped.is_empty(), "{scale} {:?}", c.clipped);
            for id in [
                "support-toggle",
                "support-cs2",
                "support-save",
                "support-view",
                "support-clear",
                "close",
            ] {
                let (r, _) = c.hits.iter().find(|(_, s)| s == id).unwrap();
                assert_eq!(c.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2), id);
            }
            if !armed && scale == 1.0 {
                fs::create_dir_all("target").unwrap();
                c.terminal_capture("support");
            }
        }
        a.act(null_mut(), "close").unwrap();
        assert!(a.page == Settings && a.terminal.clear_armed.is_none());
    }
}
