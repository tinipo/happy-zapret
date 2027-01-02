#[derive(Default)]
struct Controls {
    paused: bool,
    managed: bool,
    offer: Option<search::OfferTicket>,
    back_report: Option<Page>,
    trail: Vec<Page>,
    filters: bool,
    service: service_ui_ops::Settings,
    loading: Option<JoinHandle<(P, service_ui_ops::Settings)>>,
    hosts_changed: bool,
    notify_zap: bool,
    signalled_zap: bool,
    notify_tg: bool,
    signalled_tg: bool,
    hint: String,
    approval: Option<(&'static str, String)>,
    reply: Option<std::sync::mpsc::Receiver<(&'static str, String)>>,
}

impl Controls {
    fn inspect(&mut self, root: P) {
        if self.loading.is_some() {
            return;
        }
        self.service = Default::default();
        self.service.ip = "читаю настройки…".into();
        self.loading = Some(thread::spawn(move || {
            let settings = service_ui_ops::inspect(&root);
            (root, settings)
        }));
    }
}

impl App {
    fn poll_service(&mut self) {
        if self.terminal.controls.signalled_tg && self.terminal.tg_check.is_none() {
            if self.terminal.upgrade_tg.is_none() || !self.terminal.controls.notify_tg {
                self.terminal.controls.signalled_tg = false;
            } else if !self.toast && self.work.is_none() {
                self.terminal.controls.signalled_tg = false;
                let info = self.terminal.tg_status.clone();
                self.inform("обновление TGWSProxy", &info, "нажмите, чтобы открыть обновления", 6000);
                self.login.notice = true;
            }
        }
        if self.terminal.controls.signalled_zap && self.terminal.zap_check.is_none() {
            if !self.terminal.upgrade_zap || !self.terminal.controls.notify_zap {
                self.terminal.controls.signalled_zap = false;
            } else if !self.toast && self.work.is_none() {
                self.terminal.controls.signalled_zap = false;
                let info = self.terminal.zap_status.clone();
                self.inform(
                    "обновление zapret",
                    &info,
                    "нажмите, чтобы открыть обновления",
                    6000,
                );
                self.login.notice = true;
            }
        }
        let s = &mut self.terminal.controls;
        if let Some(job)=s.loading.take_if(|job|job.is_finished()) {
            match job.join() {
                Ok((root, settings)) if root == self.profile.root => s.service = settings,
                Ok(_) if self.page == Service => s.inspect(self.profile.root.clone()),
                Ok(_) => s.service = Default::default(),
                Err(_) => s.hint = "Ошибка чтения настроек · заново откройте сервис".into(),
            }
            self.revision = self.revision.wrapping_add(1);
        }
    }
    // Both entry points return to Main after approval. The worker reports
    // 100 only after saving an empty pool. Never reset on cancel or error.
    fn refresh_selection_pool(&mut self) {
        if self.job == "clear_pool" && self.progress == 100 && self.work.is_none() {
            self.pool = Pool::default();
        } else if self.page == Selection {
            self.pool = Pool::load(&profiles(&self.profile.root));
        }
    }
    fn clear_pool_action(&self) -> &'static str {
        if self.terminal.offline || self.terminal.pending.is_some() || self.action_blocked("clear_pool") {
            ""
        } else {
            "clear_pool"
        }
    }
    fn controls_action(&mut self, id: &str) -> Result<bool> {
        let previous = self.page;
        let nav = matches!(
            id,
            "service"
                | "monitor"
                | "selection"
                | "updates"
                | "diag"
                | "folders"
                | "history"
                | "settings"
        );
        if matches!(self.page, Main | Compact | Setup) {
            self.terminal.controls.trail.clear();
        } else if nav
            && (matches!(self.page, Service | Selection | Monitor)
                || self.page == Settings && id == "monitor")
        {
            let trail = &mut self.terminal.controls.trail;
            let target = match id {
                "service" => Service,
                "monitor" => Monitor,
                "selection" => Selection,
                "settings" => Settings,
                _ => Main,
            };
            if let Some(i) = trail.iter().position(|p| *p == target) {
                trail.truncate(i);
            } else if self.page != target && trail.last() != Some(&self.page) {
                trail.push(self.page);
            }
        }
        match id {
            "auto_update" | "zap-notify" | "tg-notify" => self.toggle_update(id, &home())?,
            "support-open" => {
                if self.page != Support {
                    self.terminal.controls.back_report = Some(self.page);
                }
                return Ok(false);
            }
            "close" if self.page == Support => {
                self.report_action("close")?;
                if let Some(page) = self.terminal.controls.back_report.take() {
                    self.page = page;
                }
            }
            "close"
                if !(self.terminal.zoom || self.page == Details && self.selected.is_some())
                    && !self.terminal.controls.trail.is_empty() =>
            {
                self.page = self.terminal.controls.trail.pop().unwrap_or(Main);
                if self.page == Service
                    && !cfg!(test)
                    && !self.terminal.offline
                    && self.job != "service-ui"
                {
                    let s = &mut self.terminal.controls;
                    s.approval = None;
                    s.hint.clear();
                    s.inspect(self.profile.root.clone());
                }
            }
            "start-check" => self.launch_with_proxy("startup", self.tg_start),
            "monitor" | "selection" | "service" => {
                if !cfg!(test) && !self.terminal.offline && self.work.is_none() {
                    self.refresh_running_state();
                }
                self.page = match id {
                    "monitor" => Monitor,
                    "selection" => Selection,
                    _ => Service,
                };
                if self.page == Service && self.job != "service-ui" {
                    let s = &mut self.terminal.controls;
                    s.filters = false;
                    s.approval = None;
                    s.hint.clear();
                    if !self.terminal.offline && !cfg!(test) {
                        s.inspect(self.profile.root.clone());
                    }
                }
            }
            "filters" | "lists" => {
                let s = &mut self.terminal.controls;
                let next = id == "filters";
                if next != s.filters && self.job != "service-ui" {
                    s.approval = None;
                    s.hint.clear();
                    s.filters = next;
                }
            }
            "offer-apply" => {
                let ticket = self
                    .terminal
                    .controls
                    .offer
                    .clone()
                    .context("Предложение устарело")?;
                self.background(Some(ticket));
            }
            "offer-decline" => {
                let ticket = self
                    .terminal
                    .controls
                    .offer
                    .as_ref()
                    .context("Предложение устарело")?;
                search::decline_offer(ticket)?;
                self.accept_queued = None;
                self.notice_offer = None;
                self.terminal.controls.offer = None;
                self.notice = None;
                self.toast = false;
            }
            "svc-dismiss" => {
                self.terminal.controls.approval = None;
                self.terminal.controls.hint.clear();
            }
            "svc-apply" if self.page == Service => {
                if let Some((op, key)) = self.terminal.controls.approval.clone() {
                    self.service_start(op, Some(key))?;
                }
            }
            s if s.starts_with("svc-") && self.page == Service => {
                self.service_start(&s[4..], None)?
            }
            _ => return Ok(false),
        }
        if self.page != previous {
            self.refresh_selection_pool();
        }
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }
    fn service_start(&mut self, op: &str, digest: Option<String>) -> Result<()> {
        ensure!(
            !self.setup
                && !self.terminal.offline
                && self.work.is_none()
                && self.terminal.controls.loading.is_none(),
            "Дождитесь завершения операции"
        );
        let preview = matches!(op, "review-hosts" | "review-ip");
        ensure!(
            matches!(op, "hosts" | "ip-update") == digest.is_some(),
            "Сначала проверьте список"
        );
        if !preview {
            let question=match op {
                "hosts"=>"Добавить проверенные строки из отчёта Flowseal в системный hosts? Они меняют адреса сайтов для всех программ на компьютере. Сначала проверьте адреса и источник. Будет создана резервная копия.",
                "hosts-undo"=>"Отменить последнее добавление в системный hosts? Если файл менялся после операции, восстановление будет отменено.",
                "previous"=>"Вернуться к предыдущей рабочей копии со всеми её настройками? Работающий zapret перезапустится. Связь может прерваться.",
                _=>"Применить выбранное изменение в новой копии zapret? Работающий профиль перезапустится. Связь может прерваться. К предыдущей копии можно вернуться через «Сервис»."
            };
            let label = match op {
                "game-disabled" => "Игровой фильтр · выключить\n\n",
                "game-all" => "Игровой фильтр · TCP и UDP\n\n",
                "game-tcp" => "Игровой фильтр · только TCP\n\n",
                "game-udp" => "Игровой фильтр · только UDP\n\n",
                "ip-list" => "IPSet · включить сохранённый список\n\n",
                "ip-none" => "IPSet · выключить\n\n",
                "ip-any" => "IPSet · все адреса\n\n",
                "ip-update" => "Обновление IPSet · включить новый список\n\n",
                "yt-disabled" => "YouTube WS · выключить\n\n",
                "yt-ws-fake" => "YouTube WS · fake\n\n",
                "yt-ws-disorder" => "YouTube WS · disorder\n\n",
                "yt-ws-disorder2" => "YouTube WS · disorder 2\n\n",
                _ => "",
            };
            if !ask(&format!("{label}{question}")) {
                return Ok(());
            }
        }
        cancel::begin()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let root = self.profile.root.clone();
        let s = &mut self.terminal.controls;
        let key = s.service.state.clone();
        s.hosts_changed = matches!(op, "hosts" | "hosts-undo");
        s.approval = None;
        s.reply = Some(rx);
        s.hint = if preview {
            "Проверяю список…"
        } else {
            "Жду подтверждения Windows и применяю изменения…"
        }
        .into();
        self.status = s.hint.clone();
        self.job = "service-ui".into();
        self.operation_started = Instant::now();
        self.progress = 1;
        self.fresh_measurement = false;
        mailbox(&STATUS).clear();
        let op = op.to_owned();
        self.work = Some(thread::spawn(move || {
            let (summary, digest) = match op.as_str() {
                "review-hosts" => hosts_review::review()?,
                "review-ip" => service_lists::review(&root)?,
                _ => (service_ui_ops::request(&op, &key, digest.as_deref())?, None),
            };
            if let Some(key) = digest {
                let cmd = if op == "review-ip" {
                    "ip-update"
                } else {
                    "hosts"
                };
                let _ = tx.send((cmd, key));
            }
            report(100, &summary, "");
            Ok(())
        }));
        Ok(())
    }
    fn service_finished(&mut self) {
        let s = &mut self.terminal.controls;
        s.approval = s.reply.take().and_then(|rx| rx.try_recv().ok());
        s.hint = self.status.clone();
        if self.progress < 0 {
            s.hint = "Изменения не подтверждены · подробности в сообщении".into();
            self.terminal.show_error(self.status.clone());
        } else {
            // Keep the original snapshot for the second, explicit approval.
            if s.approval.is_none() {
                s.inspect(self.profile.root.clone());
            }
            if s.approval.is_some() && self.page == Service {
                s.filters = false;
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }
    fn primary_task(&self) -> (&'static str, &'static str) {
        #[cfg(feature = "motion-preview")]
        if self.preview_checking() {
            return ("отменить", "preview-cancel");
        }
        if self.job == "service-ui" {
            ("сервис занят", "")
        } else if self.job == "clear_pool" {
            ("очищаю скрытый пул", "")
        } else if self.job == "watch" {
            ("проверяю в фоне", "")
        } else if self.work.is_some() {
            ("отменить", "cancel")
        } else if self.terminal.controls.paused {
            ("возобновить", "resume")
        } else if self.terminal.unknown {
            ("диагностика", "diag")
        } else if self.terminal.stopped {
            ("запустить и проверить", "start-check")
        } else {
            ("проверить связь", "check")
        }
    }
    fn watch_label(&self) -> &'static str {
        if !self.search.enabled {
            "выкл"
        } else if self.watch_paused || self.terminal.controls.paused {
            "пауза"
        } else if self.search.auto {
            "авто"
        } else {
            "вручную"
        }
    }
    fn offer_row(&self, c: &mut Canvas, y: i32) -> bool {
        let Some(ticket) = &self.terminal.controls.offer else {
            return false;
        };
        if !self.search.enabled
            || self.search.auto
            || self.terminal.controls.paused
            || self.watch_paused
        {
            return false;
        }
        c.text(
            (34, y + 8, 394, 16),
            &format!("Предложена замена  →  {}", ticket.name),
            c.accent,
            true,
            true,
            0,
        );
        let free = self.work.is_none() && self.probing.is_none();
        let queued = self.accept_queued.as_ref() == Some(ticket);
        c.primary(
            434,
            y,
            274,
            38,
            if queued {
                "после проверки"
            } else {
                "принять · Ctrl + Alt + L"
            },
            if !queued && self.probing.is_none() && !self.action_blocked("offer-apply") {
                "offer-apply"
            } else {
                ""
            },
        );
        c.link(
            714,
            y,
            164,
            38,
            "оставить текущий",
            if free { "offer-decline" } else { "" },
        );
        true
    }
    fn main_actions(&self, c: &mut Canvas) {
        let (name, id) = self.primary_task();
        let pending = self.terminal.pending.as_ref().map(|p| p.action.as_str());
        if let Some(action) = pending {
            c.button((34, 445, 270, 48), "назад к выбору", "selection", 0);
            let x = if action == "connected" { 608 } else { 320 };
            c.primary(x, 445, 270, 48, "[ подтвердить ]", action);
        } else {
            c.primary(34, 445, 270, 48, name, id);
            c.button((321, 445, 270, 48), "подбор профиля", "selection", 0);
            c.button(
                (608, 445, 270, 48),
                &format!("мониторинг · {}", self.watch_label()),
                "monitor",
                0,
            );
        }
        if self.terminal.offline {
            c.link(
                230,
                506,
                452,
                38,
                if MOTION_PREVIEW { "тест интерфейса · изменения до закрытия окна" } else { "[ просмотр · служба недоступна ]" },
                "offline-notice",
            );
        } else if pending.is_some() || !self.offer_row(c, 506) {
            let hint = if pending.is_some() {
                "Подтверждение действует 8 секунд. Во время игры лучше отложить подбор."
            } else if self.terminal.controls.paused {
                "Пауза включена в трее. Нажмите «возобновить», чтобы вернуть связь."
            } else if self.terminal.stopped {
                "При запуске проверим сохранённый профиль. При повторном сбое начнётся подбор."
            } else if self.terminal.unknown {
                "Не удалось определить активный профиль. Проверьте диагностику."
            } else if self.watch_paused {
                "Мониторинг на паузе. Проверьте доступность Ctrl + Alt + L."
            } else if self.search.enabled && self.search.auto {
                "Автозамена включена. Перед переключением появится предупреждение."
            } else if self.search.enabled {
                "Проверка каждые 15 с. Принять предложенную замену можно по Ctrl + Alt + L."
            } else if self.auto {
                "При входе в Windows проверю связь. Подбор начнётся при повторном сбое."
            } else {
                "Проверка сохраняет профиль. Включите автозапуск для проверки при входе в Windows."
            };
            c.text((34, 514, 844, 14), hint, 205, true, false, 0);
        }
        c.rule(34, 555, 844);
        c.link(
            28,
            563,
            150,
            38,
            &checked(self.auto, "автозапуск"),
            if self.action_blocked("auto") {
                ""
            } else {
                "auto"
            },
        );
        c.link(274, 563, 182, 38, "отчёт о работе", "support-open");
        c.link(552, 563, 115, 38, "журнал ↗", "log");
        c.link(732, 563, 146, 38, "Очистить пул", self.clear_pool_action());
    }
    fn controls_page(&self, c: &mut Canvas, page: Page) {
        self.brand(c, page);
        let title = match page {
            Monitor => "мониторинг",
            Selection => "подбор профиля",
            _ => "сервис zapret",
        };
        c.text((408, 18, 360, 16), title, 238, true, true, 0);
        let busy = self.work.is_some();
        let free = |id| if busy { "" } else { id };
        if page == Selection {
            c.text(
                (34, 79, 844, 23),
                "Как проверить профили?",
                255,
                true,
                true,
                0,
            );
            c.t(
                34,
                117,
                844,
                15,
                "Во время игры используйте мониторинг. Ручной подбор может прервать связь.",
            );
            for (i, (label, id, top, bottom)) in [
                (
                    "с текущей связью",
                    "connected",
                    "Текущий профиль остаётся активным во время тестов.",
                    "При смене возможен короткий перерыв.",
                ),
                (
                    "быстрый подбор",
                    "quick",
                    "До трёх профилей, включая текущий.",
                    "Подходит для быстрой проверки вне игры.",
                ),
                (
                    "полный подбор",
                    "scan",
                    "Проверить профили из очереди, сохранить сравнение.",
                    "Может занять несколько минут. Возможны обрывы.",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 158 + 86 * i as i32;
                c.rule(34, y, 844);
                c.button((34, y + 19, 248, 48), label, free(id), 0);
                c.text((309, y + 18, 569, 16), top, 244, true, true, 0);
                c.t(309, y + 47, 569, 14, bottom);
            }
            c.rule(34, 416, 844);
            c.t(34, 452, 208, 15, "Параллельные проверки");
            self.threads(c, 267, 442);
            c.t(422, 453, 456, 14, "Больше потоков — выше нагрузка на сеть.");
            let hint = if c.hot == "clear_pool" {
                "Очистка вернёт профили в подбор и сбросит счётчики неудач. Замеры сохранятся."
            } else {
                "Перед подбором появится подтверждение. Отменить проверку можно на главном экране."
            };
            c.t(34, 503, 844, 14, hint);
            c.rule(34, 545, 844);
            c.link(22, 556, 148, 38, "мониторинг", "monitor");
            c.link(276, 556, 222, 38, "сравнить профили", free("history"));
            c.button(
                (606, 556, 272, 38),
                &format!("очистить скрытый пул · {}", self.pool.hidden_count()),
                self.clear_pool_action(),
                0,
            );
        } else if page == Monitor {
            c.text((34, 79, 844, 23), "Когда менять профиль?", 255, true, true, 0);
            c.t(
                34,
                117,
                844,
                15,
                "При сбое приложение проверяет другие профили в фоне. Интервал мониторинга — 15 с.",
            );
            for (i, (id, label, top, bottom)) in [
                (
                    "mode-manual",
                    "по подтверждению",
                    "Для игры и звонков · Ctrl + Alt + L",
                    "Вы решаете, когда принять замену. Предложение действует до 15 минут.",
                ),
                (
                    "mode-auto",
                    "автоматически",
                    "Смена после предупреждения и повторной проверки",
                    "Профиль может смениться во время игры. Возможен обрыв связи.",
                ),
                (
                    "mode-off",
                    "выключен",
                    "Без проверок во время работы",
                    "Проверка при входе в Windows зависит от автозапуска.",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 154 + 88 * i as i32;
                let active = if self.search.enabled {
                    usize::from(self.search.auto)
                } else {
                    2
                };
                c.rule(34, y, 844);
                if active == i {
                    let n = c.hits.len();
                    c.primary(34, y + 21, 232, 46, &format!("[x] {label}"), id);
                    c.hits.truncate(n);
                } else {
                    c.button(
                        (34, y + 21, 232, 46),
                        label,
                        if i == 2 { id } else { free(id) },
                        0,
                    )
                }
                c.text((288, y + 17, 590, 16), top, 247, true, true, 0);
                c.t(288, y + 47, 590, 14, bottom);
            }
            c.rule(34, 418, 844);
            if !self.offer_row(c, 436) {
                let state = if self.watch_paused {
                    "Пауза · горячая клавиша занята или трей недоступен."
                } else if self.terminal.controls.paused {
                    "Пауза · возобновите zapret на главном экране."
                } else if self.terminal.stopped {
                    "Запустите профиль на главном экране."
                } else if self.search.enabled && !self.terminal.controls.managed {
                    "Для фонового подбора перезапустите zapret через трей в удобный момент."
                } else if !self.search.enabled {
                    "Мониторинг выключен."
                } else if self.search.auto {
                    "Автозамена включена."
                } else {
                    "Готовой замены пока нет. При её появлении вы увидите уведомление."
                };
                c.text((34, 447, 844, 15), state, c.accent, true, true, 0);
            }
            c.t(34,497,844,14,"Фоновые тесты используют сеть. При нестабильной связи уменьшите число потоков в «Подборе».");
            c.rule(34, 545, 844);
            c.link(
                24,
                556,
                165,
                38,
                &checked(self.auto, "автозапуск"),
                if self.action_blocked("auto") {
                    ""
                } else {
                    "auto"
                },
            );
            c.link(343, 556, 226, 38, "настройки подбора", "selection");
            c.link(690, 556, 188, 38, "отчёт о работе", "support-open");
        } else {
            self.service_page(c);
        }
    }
    fn service_page(&self, c: &mut Canvas) {
        let s = &self.terminal.controls;
        let cfg = &s.service;
        let free = |id| if self.work.is_some() { "" } else { id };
        let ready = |id| {
            if s.loading.is_some() || self.terminal.offline {
                ""
            } else {
                free(id)
            }
        };
        let edit = |id| {
            if cfg.state.is_empty() || s.loading.is_some() {
                ""
            } else {
                free(id)
            }
        };
        for (x, id, label, on) in [
            (34, "lists", "списки и файлы", !s.filters),
            (282, "filters", "фильтры", s.filters),
        ] {
            if on {
                c.primary(x, 78, 234, 40, label, id)
            } else {
                c.button((x, 78, 234, 40), label, id, 0)
            }
        }
        c.link(648, 78, 230, 40, "диагностика", free("diag"));
        c.rule(34, 135, 844);
        if !s.filters {
            c.text(
                (34, 154, 410, 19),
                "IPSet · адреса для фильтра",
                255,
                true,
                true,
                0,
            );
            c.t(34, 190, 500, 15, &format!("Сейчас · {}", cfg.ip));
            c.t(
                34,
                219,
                742,
                14,
                "Сравнить рабочий список с обновлением из источника zapret.",
            );
            c.button(
                (621, 168, 257, 48),
                "проверить IPSet",
                edit("svc-review-ip"),
                0,
            );
            c.rule(34, 256, 844);
            c.text(
                (34, 277, 539, 19),
                "Hosts · системный файл Windows",
                255,
                true,
                true,
                0,
            );
            c.t(
                34,
                313,
                567,
                14,
                "Откроется отчёт с адресами Flowseal. Проверьте его перед записью.",
            );
            c.t(
                34,
                342,
                570,
                14,
                "Добавляются только новые имена. Конфликты будут пропущены.",
            );
            c.button(
                (621, 280, 257, 46),
                "посмотреть изменения",
                ready("svc-review-hosts"),
                0,
            );
            if cfg.hosts_undo {
                c.link(
                    621,
                    333,
                    257,
                    36,
                    "отменить правку hosts",
                    free("svc-hosts-undo"),
                )
            }
        } else {
            for (i, (title, chosen, opts)) in [
                (
                    "Игровой фильтр",
                    cfg.game.as_str(),
                    [
                        ("выкл", "disabled", "svc-game-disabled"),
                        ("TCP", "tcp", "svc-game-tcp"),
                        ("UDP", "udp", "svc-game-udp"),
                        ("TCP + UDP", "all", "svc-game-all"),
                    ],
                ),
                (
                    "YouTube WS",
                    cfg.ws.as_str(),
                    [
                        ("выкл", "disabled", "svc-yt-disabled"),
                        ("fake", "ws-fake", "svc-yt-ws-fake"),
                        ("disorder", "ws-disorder", "svc-yt-ws-disorder"),
                        ("disorder 2", "ws-disorder2", "svc-yt-ws-disorder2"),
                    ],
                ),
                (
                    "IPSet",
                    cfg.ip.split(" · ").next().unwrap_or(""),
                    [
                        ("выкл", "выключен", "svc-ip-none"),
                        ("по списку", "по списку", "svc-ip-list"),
                        ("все адреса", "все адреса", "svc-ip-any"),
                        ("", "", ""),
                    ],
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 158 + i as i32 * 77;
                c.text((34, y + 10, 185, 16), title, 245, true, true, 0);
                for (j, (label, value, id)) in opts.into_iter().enumerate() {
                    if id.is_empty() {
                        continue;
                    }
                    let x = 220 + j as i32 * 167;
                    if chosen == value {
                        let n = c.hits.len();
                        c.primary(x, y, 157, 44, &format!("[x] {label}"), edit(id));
                        c.hits.truncate(n);
                    } else {
                        c.button((x, y, 157, 44), label, edit(id), 0)
                    }
                }
            }
        }
        c.rule(34, 381, 844);
        let hint = if !s.hint.is_empty() {
            &s.hint
        } else if s.loading.is_some() {
            "Проверяю рабочую копию и доступность отката…"
        } else if cfg.state.is_empty() {
            "Проверьте версию zapret (2.0.0) и доступность файлов настроек."
        } else {
            "Фильтры и IPSet применяются в новой копии. При перезапуске возможен обрыв связи."
        };
        c.text((34, 399, 844, 15), hint, c.accent, true, false, 0);
        if let Some((op, _)) = &s.approval {
            c.primary(
                34,
                433,
                288,
                42,
                if *op == "hosts" {
                    "добавить в hosts"
                } else {
                    "обновить IPSet"
                },
                free("svc-apply"),
            );
            c.link(333, 433, 149, 42, "отмена", free("svc-dismiss"));
        } else if cfg.undo {
            c.button(
                (34, 433, 359, 42),
                "вернуть предыдущую копию",
                free("svc-previous"),
                0,
            );
        } else {
            c.t(34, 447, 401, 14, "Запись только с подтверждением Windows.");
        }
        c.rule(34, 502, 844);
        c.link(24, 526, 160, 40, "папка zapret ↗", "root");
        c.link(232, 526, 193, 40, "сменить источник", free("folders"));
        c.link(472, 526, 189, 40, "журнал ↗", free("log"));
        c.link(710, 526, 168, 40, "подбор профиля", "selection");
    }
}
