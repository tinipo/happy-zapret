// Runtime preference files are intentionally independent of proxy autostart.
const UPDATE_SWITCHES: [&str; 3] = ["auto_update", "zap-notify", "tg-notify"];
const UPDATE_FILES: [&str; 3] = ["auto-update.txt", "check-zapret.txt", "check-tgwsproxy.txt"];
const UPDATE_CHECKS: [&str; 3] = ["lookup", "check-zap", "check-tg"];

struct UpdateRow<'a> {
    title: &'static str,
    version: &'a str,
    status: &'a str,
    switch: &'static str,
    check: &'static str,
    selected: bool,
    checking: bool,
    error: bool,
    available: bool,
    releases: &'static str,
    install: &'static str,
}

impl App {
    fn load_update_choices(&mut self, dir: &Path) {
        let [app, zap, tg] = UPDATE_FILES.map(|name| read(dir.join(name)).trim() == "1");
        self.auto_update = app;
        self.terminal.controls.notify_zap = zap;
        self.terminal.controls.notify_tg = tg;
    }

    fn update_choices(&self) -> [bool; 3] {
        [
            self.auto_update,
            self.terminal.controls.notify_zap,
            self.terminal.controls.notify_tg,
        ]
    }

    fn toggle_update(&mut self, id: &str, dir: &Path) -> Result<()> {
        let (_, (file, enabled)) = UPDATE_SWITCHES
            .into_iter()
            .zip(UPDATE_FILES.into_iter().zip(self.update_choices()))
            .find(|(key, _)| *key == id)
            .context("Неизвестный компонент")?;
        let next = !enabled;
        atomic(dir.join(file), if next { "1" } else { "0" })?;
        match id {
            "auto_update" => {
                self.auto_update = next;
                self.auto_pending = false;
                if !next {
                    self.login.notify = false;
                }
            }
            "zap-notify" => {
                self.terminal.controls.notify_zap = next;
                if !next {
                    self.terminal.controls.signalled_zap = false;
                }
            }
            _ => {
                self.terminal.controls.notify_tg = next;
                if !next {
                    self.terminal.controls.signalled_tg = false;
                }
            }
        }
        Ok(())
    }

    fn requested_updates(&self, id: &str) -> [bool; 3] {
        if id == "check-all" {
            let enabled = self.update_choices();
            if enabled.contains(&true) {
                enabled
            } else {
                [true; 3]
            }
        } else {
            UPDATE_CHECKS.map(|key| key == id)
        }
    }

    fn check_tg_version(&mut self) {
        self.terminal.update_errors[2] = None;
        self.terminal.upgrade_tg = None;
        self.terminal.tg_status.clear();
        self.terminal.tg_check = Some(thread::spawn(tg_release));
    }

    fn update_busy(&self) -> [bool; 3] {
        [
            self.lookup.is_some(),
            self.terminal.zap_check.is_some(),
            self.terminal.tg_check.is_some(),
        ]
    }

    fn check_components(&mut self, selected: [bool; 3]) -> Result<()> {
        if !selected.contains(&true) || self.terminal.offline || self.setup || self.work.is_some() {
            return Ok(());
        }
        if !self.update_busy().contains(&true) {
            cancel::begin()?;
        }
        if selected[0] && self.lookup.is_none() {
            self.terminal.update_errors[0] = None;
            self.terminal.app_status.clear();
            self.release = None;
            self.auto_pending = false;
            self.lookup = Some(thread::spawn(latest_app_tag));
        }
        if selected[1] && self.terminal.zap_check.is_none() {
            self.check_zap_version();
        }
        if selected[2] && self.terminal.tg_check.is_none() {
            self.check_tg_version();
        }
        Ok(())
    }

    fn has_component_update(&self) -> bool {
        self.release.is_some() || self.terminal.upgrade_zap || self.terminal.upgrade_tg.is_some()
    }

    fn sync_zap_version(&mut self, local: String) {
        if self.version == local {
            return;
        }
        self.version = local;
        // A check made for the old source may arrive after an import.
        // Forget that one reply, along with the prior source's install action.
        self.terminal.zap_check = None;
        self.terminal.controls.signalled_zap = false;
        self.terminal.upgrade_zap = false;
        self.terminal.update_errors[1] = None;
        self.terminal.zap_status.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    fn finish_component_update(&mut self) {
        let [app_error, zap_error, tg_error] = &mut self.terminal.update_errors;
        let error = match self.job.as_str() {
            "self" => app_error,
            "latest" => zap_error,
            "update-tg" => tg_error,
            _ => return,
        };
        if self.progress != 100 && self.progress >= 0 {
            self.status = format!(
                "Нет подтверждения установки · последний этап {}%",
                self.progress
            );
            self.progress = -1;
        }
        let failed = self.progress < 0;
        *error = failed.then(|| self.status.clone());
        let result = if failed {
            "ошибка обновления"
        } else {
            "установлено"
        }
        .to_owned();
        match self.job.as_str() {
            "self" => {
                self.release = None;
                self.terminal.app_status = result;
            }
            "latest" if !failed && self.status == ZAP_DECLINED => {
                self.terminal.zap_status = "обновление отменено".into();
            }
            "latest" => {
                self.terminal.upgrade_zap = false;
                self.terminal.zap_status = if !failed
                    && self.status == "Установлена актуальная версия"
                {
                    "актуально".into()
                } else {
                    result
                };
            }
            _ => {
                if !failed && self.status == PROXY_DECLINED {
                    self.terminal.tg_status = "обновление отменено".into();
                    self.revision = self.revision.wrapping_add(1);
                    return;
                }
                let version = filever(&tgpath());
                self.tg_version = format!("v{version}");
                self.terminal.upgrade_tg = None;
                self.terminal.tg_status = result;
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    fn terminal_updates(&self, c: &mut Canvas) {
        self.brand(c, Updates);
        c.text((408, 18, 266, 16), "обновления", 238, true, true, 0);
        if matches!(self.job.as_str(), "self" | "update-tg" | "latest") {
            let (title, hint) = match self.job.as_str() {
                "self" => (
                    "обновление happy zapret",
                    "после подтверждения Windows приложение перезапустится. настройки сохранятся.",
                ),
                "latest" => (
                    "обновление zapret",
                    "после подтверждения профиль может кратко отключиться.",
                ),
                _ => (
                    "обновление TGWSProxy",
                    "сначала проверим файл. перезапуск работающего прокси потребует подтверждения.",
                ),
            };
            c.t(34, 124, 810, 27, title);
            c.t(34, 187, 822, 15, hint);
            c.t(34, 298, 810, 16, &self.status);
            self.paint_meter(c, Updates);
            c.text(
                (34, 376, 844, 16),
                &format!("{}%", self.display_percent()),
                c.accent,
                true,
                true,
                2,
            );
            return;
        }

        let enabled = self.update_choices();
        let working = self.update_busy();
        let tg_version = self.tg_version.split(" /").next().unwrap_or_default();
        let tg_missing = matches!(tg_version, "" | "v—" | "—");
        let app_version = format!("v{VERSION}");
        let rows = [
            UpdateRow {
                title: "happy zapret",
                version: &app_version,
                status: &self.terminal.app_status,
                switch: UPDATE_SWITCHES[0],
                check: UPDATE_CHECKS[0],
                selected: enabled[0],
                checking: working[0],
                error: self.terminal.update_errors[0].is_some(),
                available: self.release.is_some(),
                releases: "releases",
                install: "self",
            },
            UpdateRow {
                title: "zapret",
                version: &self.version,
                status: &self.terminal.zap_status,
                switch: UPDATE_SWITCHES[1],
                check: UPDATE_CHECKS[1],
                selected: enabled[1],
                checking: working[1],
                error: self.terminal.update_errors[1].is_some(),
                available: self.terminal.upgrade_zap,
                releases: "zap-releases",
                install: "latest",
            },
            UpdateRow {
                title: "TGWSProxy",
                version: if tg_missing {
                    "нет версии"
                } else {
                    tg_version
                },
                status: &self.terminal.tg_status,
                switch: UPDATE_SWITCHES[2],
                check: UPDATE_CHECKS[2],
                selected: enabled[2],
                checking: working[2],
                error: self.terminal.update_errors[2].is_some(),
                available: self.terminal.upgrade_tg.is_some(),
                releases: "tg",
                install: "update-tg",
            },
        ];
        let idle = self.work.is_none();
        let manual = !enabled.contains(&true);

        c.t(
            34,
            78,
            815,
            15,
            "отметьте компоненты для проверки при запуске",
        );
        for (i, (y, row)) in (106..).step_by(70).zip(rows).enumerate() {
            let name = checked(row.selected, row.title);
            c.target(31, y, 310, 53, row.switch);
            c.text(
                (34, y + 3, 310, 16),
                &name,
                if c.hot == row.switch { c.hover() } else { 246 },
                true,
                true,
                0,
            );
            c.text((74, y + 27, 278, 14), row.version, 191, true, false, 0);
            if self.terminal.changing == row.switch && self.terminal.pulse().is_some() {
                self.update_sparks(c, i);
            }
            let text = if row.checking {
                "проверяю…"
            } else if row.status.is_empty() {
                "ещё не проверяли"
            } else {
                row.status
            };
            c.text(
                (356, y + if row.error { 2 } else { 15 }, 228, 14),
                text,
                if row.available { c.accent } else { 213 },
                true,
                false,
                0,
            );
            if row.error {
                c.link(
                    355,
                    y + 22,
                    157,
                    31,
                    "[ подробнее ]",
                    &format!("failure-{i}"),
                );
            }
            c.link(586, y + 6, 126, 40, "релизы ↗", row.releases);
            let button = if row.available {
                row.install
            } else {
                row.check
            };
            let locked =
                !idle || row.checking || (button == "update-tg" && self.login.proxy.is_some());
            let id = if locked { "" } else { button };
            if row.available && !row.checking {
                c.primary(
                    718,
                    y + 6,
                    160,
                    40,
                    if row.install == "update-tg" && tg_missing {
                        "скачать"
                    } else {
                        "обновить"
                    },
                    id,
                );
            } else {
                c.button(
                    (718, y + 6, 160, 40),
                    if row.checking {
                        "проверка…"
                    } else {
                        "проверить"
                    },
                    id,
                    0,
                );
            }
            c.fill(34, y + 60, 844, 1, 50);
        }
        let busy = working.contains(&true);
        c.primary(
            34,
            323,
            255,
            43,
            if busy {
                "проверяю…"
            } else if manual {
                "проверить все"
            } else {
                "проверить выбранные"
            },
            if !idle || busy { "" } else { "check-all" },
        );
        let info = if !idle {
            "дождитесь завершения текущей операции"
        } else if self.login.proxy.is_some() {
            "завершаю проверку порта TGWSProxy"
        } else if manual {
            "автопроверка выключена"
        } else {
            "при запуске проверяем только версии"
        };
        c.text((315, 323, 560, 14), info, 224, true, false, 0);
        c.text(
            (315, 345, 560, 14),
            "для установки нажмите кнопку в нужной строке",
            194,
            true,
            false,
            0,
        );
        c.rule(34, 390, 844);
        c.t(34, 411, 844, 16, "happy zapret  /  установка из файла");
        c.button(
            (34, 453, 415, 39),
            "вставить sha-256",
            if idle { "paste" } else { "" },
            0,
        );
        c.button(
            (462, 453, 416, 39),
            "выбрать файл…",
            if idle { "local" } else { "" },
            0,
        );
        c.text(
            (34, 506, 844, 14),
            if self.hash.is_empty() {
                "скопируйте sha-256 из описания релиза и нажмите ctrl + v"
            } else {
                &self.hash
            },
            206,
            true,
            false,
            0,
        );
        c.link(765, 552, 113, 38, "готово", "close");
    }
}
