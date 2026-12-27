impl App {
    fn report_page(&self, c: &mut Canvas) {
        self.brand(c, Support);
        c.text(408, 18, 330, 16, "отчёт о работе", 238, true, true, 0);
        let recording = support::enabled();
        let armed = self.terminal.clear_armed.is_some();
        let label = if support::failed() {
            "ошибка записи"
        } else if recording {
            "запись включена"
        } else {
            "запись выключена"
        };
        c.text(34, 91, 525, 27, label, c.accent, true, true, 0);
        c.text(
            34,
            140,
            810,
            15,
            "отчёт хранится на этом компьютере. автоматической отправки нет.",
            232,
            true,
            false,
            0,
        );
        c.primary(
            650,
            86,
            228,
            42,
            if recording {
                "остановить запись"
            } else {
                "включить запись"
            },
            "support-toggle",
        );
        c.rule(34, 192, 844);
        for (i, (key, value)) in [
            (
                "записываем",
                "время, версию, профиль, режим и состояние трея",
            ),
            (
                "соединение",
                "задержки и ошибки сервисов, причины пропуска проверок",
            ),
            (
                "переключения",
                "предложения, подтверждение, результат и смену фокуса",
            ),
            (
                "не включаем",
                "ip, ссылки, пути, имена пользователей и заголовки окон",
            ),
            ("лимит", "512 киб · старые записи удаляются первыми"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 216 + i as i32 * 36;
            c.text(34, y, 165, 14, key, 175, true, false, 0);
            c.text(210, y, 668, 15, value, 243, true, false, 0);
        }
        c.rule(34, 402, 844);
        c.text(
            34,
            424,
            844,
            15,
            "включите запись перед сбоем. после него проверьте отчёт и сохраните копию.",
            231,
            true,
            false,
            0,
        );
        c.button(34, 466, 224, 40, "просмотреть ↗", "support-view", 0);
        c.button(272, 466, 309, 40, "сохранить в загрузки", "support-save", 0);
        c.link(
            600,
            466,
            278,
            40,
            if armed {
                "[ подтвердить очистку ]"
            } else {
                "остановить и очистить"
            },
            "support-clear",
        );
        let text = if armed {
            "копии в загрузках останутся. нажмите ещё раз для очистки."
        } else {
            &self.terminal.report_status
        };
        c.text(34, 519, 844, 14, text, c.accent, true, false, 0);
        c.rule(34, 554, 844);
        c.link(740, 560, 138, 39, "[ назад ]", "close");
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
                self.record_state();
            }
            "support-toggle" => {
                support::set(!support::enabled())?;
                self.record_state();
                self.terminal.report_status = if support::enabled() {
                    "запись продолжится после перезапуска"
                } else {
                    "запись остановлена · отчёт сохранён на компьютере"
                }
                .into();
            }
            "support-view" | "support-save" => {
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
                    self.terminal.report_status.clear();
                }
            }
            "support-clear" if !armed => self.terminal.clear_armed = Some(Instant::now()),
            "support-clear" => {
                support::clear()?;
                self.terminal.report_status = "запись выключена · локальный отчёт удалён".into();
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
    let copy = dir.join(
        a.terminal
            .report_status
            .strip_prefix("загрузки · ")
            .unwrap(),
    );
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
