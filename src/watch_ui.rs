// Search progress may overwrite STATUS before the next UI tick.
static WATCH_SAMPLE: Mutex<Option<String>> = Mutex::new(None);
const OFFER_MS: u64 = 8_500;
fn configure_watch(cfg: search::Settings) -> Result<bool> {
    let h = tray();
    let mode = if !cfg.enabled {
        0
    } else if cfg.auto {
        2
    } else {
        1
    };
    if h.is_null() {
        support::event("мониторинг · трей отсутствует");
        bail!("трей недоступен");
    }
    match tray_request(h, WM_APP + 4, mode) {
        Some(1) => Ok(true),
        Some(2) => {
            support::event("мониторинг · горячая клавиша занята, ожидается повтор");
            Ok(false)
        }
        None => {
            support::event("мониторинг · трей не отвечает");
            bail!("трей не отвечает")
        }
        _ => {
            support::event("мониторинг · ошибка таймера");
            bail!("не удалось запустить таймер мониторинга")
        }
    }
}
impl App {
    fn watch_ready(&mut self, ready: bool) {
        self.watch_paused = !ready;
        if !ready {
            self.inform(
                "мониторинг на паузе",
                "ctrl + alt + L занято",
                "повтор через 15 с · автозамены не будет",
                8500,
            );
        }
    }
    fn record_state(&self) {
        if !support::enabled() {
            return;
        }
        let h = tray();
        let status = tray_request(h, WM_APP + 5, 0);
        support::state(self.search, &self.profile, pause_state(), status);
    }
    fn notice_text(&self, c: &mut Canvas, line: &str) {
        if let Some((label, profile)) = line.split_once('\n') {
            c.text((18, 94, 275, 15), label, 206, true, false, 0);
            c.text((18, 121, 275, 17), profile, 255, true, true, 0);
        } else {
            c.text((18, 105, 275, 16), line, 233, true, false, 0);
        }
    }
    fn inform(&mut self, title: &str, line: &str, hint: &str, duration: u64) {
        #[cfg(feature = "terminal")]
        {
            self.terminal.toast_fx = ToastFx {
                changed: Some(Instant::now()),
                ..Default::default()
            };
        }
        self.login.notice = false;
        self.notice = Some([title.into(), line.into(), hint.into()]);
        self.toast = true;
        self.until = Instant::now().checked_add(ms(duration));
        self.revision = self.revision.wrapping_add(1);
    }
    fn switched_notice(&mut self, _old: &str, new: &str) {
        self.inform("замена выполнена", new, "новый профиль прошёл проверку", 3800);
        #[cfg(feature = "terminal")]
        if !_old.is_empty() && _old != new {
            self.terminal.toast_fx.previous = Some(_old.to_owned());
        }
    }
    fn stale_offer(&mut self, live: Option<search::OfferTicket>) {
        support::event("пропуск · нет подтверждённого предложения");
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            self.terminal.controls.offer.clone_from(&live);
        }
        // A newly published suggestion can arrive just before an old
        // queued confirmation is rejected. Keep the new notice visible.
        if live.is_some() && self.notice_offer == live && self.toast {
            return;
        }
        self.notice_offer = None;
        self.inform(
            "нет подтверждённой замены",
            "профиль не переключён",
            "проверьте предложение в мониторинге",
            4500,
        );
    }

    fn accept_hotkey(&mut self, signal: isize) {
        if self.setup || !self.search.enabled || self.search.auto
            || (self.work.is_some() && self.job != "watch")
        {
            return;
        }
        let seen = self.notice_offer.as_ref();
        #[cfg(feature = "terminal")]
        let seen = seen.or(self.terminal.controls.offer.as_ref());
        match search::pending_ticket() {
            Some(t) if t.signal() == signal && seen.is_none_or(|shown| shown == &t) => {
                self.background(Some(t));
            }
            _ => self.stale_offer(search::offer_for_ui(&self.profile.root)),
        }
    }

    fn background(&mut self, ticket: Option<search::OfferTicket>) {
        let accept = ticket.is_some();
        support::event(if accept {
            "получено подтверждение замены"
        } else {
            "таймер мониторинга"
        });
        if self.watch_paused {
            let expected = if self.search.auto { 3 } else { 2 };
            if tray_request(tray(), WM_APP + 5, 0) != Some(expected) {
                support::event("пропуск · таймер или горячая клавиша недоступны");
                return;
            }
            self.watch_paused = false;
            self.revision = self.revision.wrapping_add(1);
            support::event("мониторинг возобновлён");
        }
        if self.setup || !self.search.enabled || (accept && self.search.auto) {
            support::event("пропуск · мониторинг выключен");
            return;
        }
        if pause_state() != 0 {
            support::event("пропуск · пауза");
            return;
        }
        if accept && self.job == "watch" && self.work.is_some() {
            if self.accept_queued.is_none() && !self.watch_failed && cancelled().is_ok() {
                if search::pending_ticket() != ticket {
                    self.stale_offer(search::offer_for_ui(&self.profile.root));
                    return;
                }
                support::event("подтверждение в очереди");
                self.accept_queued = ticket;
                self.revision = self.revision.wrapping_add(1);
            }
            return;
        }
        if self.work.is_some() || self.probing.is_some() {
            support::event("пропуск · идёт другая проверка");
            return;
        }
        if accept {
            let live = search::offer_for_ui(&self.profile.root);
            if live != ticket {
                self.stale_offer(live);
                return;
            }
        }
        if let Err(e) = cancel::begin() {
            support::failure(&format!("{e:#}"));
            self.inform("проверка не началась", &format!("{e:#}"), "", 4500);
            return;
        }
        self.job = if accept { "accept" } else { "watch" }.into();
        self.watch_failed = false;
        self.operation_started = Instant::now();
        support::job(&self.job);

        mailbox(&STATUS).clear();
        if let Some(t) = &ticket {
            self.inform(
                "проверяю замену",
                &t.name,
                "смена только при подтверждённом сбое",
                3500,
            );
        }
        self.work = Some(thread::spawn(move || {
            if let Some(t) = ticket {
                dispatch(&t.request())
            } else {
                search::tick(|sample| *mailbox(&WATCH_SAMPLE) = Some(sample))
            }
        }));
    }
    fn watch_message(&mut self, s: &str) {
        self.watch_failed |= s.starts_with("-1\n");
        let msg = s.lines().nth(1).unwrap_or_default();
        if matches!(s.lines().next(), Some("98" | "99")) || msg == "Подбор отменён" {
            support::event(if s.starts_with("99\n") {
                "восстановление исходного состояния"
            } else {
                "отмена или завершение процессов"
            });
            self.status = msg.into();
            self.revision = self.revision.wrapping_add(1);
        } else if msg == "перепроверка · 3 свежих + 2 недавних" {
            support::event("перепроверка · 3 свежих + 2 недавних");
        } else if msg == "перепроверка · 5 свежих" {
            support::event("перепроверка · 5 свежих");
        } else if let Some(name) = msg.strip_prefix("только вручную · ") {
            support::event("компромисс · профиль сохранён");
            self.inform(
                "нужен ваш выбор",
                &format!("{name} · есть компромисс"),
                "текущий профиль сохранён · выбор через трей",
                8500,
            );
        } else if let Some(name) = msg.strip_prefix("замена готова · ") {
            if self.search.auto || !self.search.enabled {
                return;
            }
            if !cfg!(test) {
                let Some(ticket) = search::pending_ticket().filter(|t| t.name == name) else {
                    return;
                };
                self.notice_offer = Some(ticket.clone());
                #[cfg(feature = "terminal")]
                if self.terminal.enabled {
                    self.terminal.controls.offer = Some(ticket);
                }
            }
            support::candidate(name, false);
            self.inform(
                "проблемы с сетью",
                &format!("найден лучший профиль\n{name}"),
                "ctrl + alt + L · сменить в течение 15 минут",
                OFFER_MS,
            );
        } else if let Some(name) = msg.strip_prefix("найдена замена · ") {
            if !self.search.auto || !self.search.enabled {
                return;
            }
            support::candidate(name, true);
            self.inform(
                "проблемы с сетью",
                &format!("найден лучший профиль\n{name}"),
                "автозамена · переключаю профиль",
                4500,
            );
        } else if let Some(expected) = msg.strip_suffix(" · замена выполнена").filter(|name| {
            s.lines().next() == Some("100") && !name.is_empty()
                && s.lines().nth(2).is_some_and(|row| {
                    row.split_once('|').is_some_and(|(alt, _)| alt == *name)
                        && !parse(row)[0].is_empty()
                })
        }) {
            let previous = short(&self.profile.alt).to_owned();
            self.apply(s);
            support::samples("замена выполнена", &self.alt, &self.data);
            if !cfg!(feature = "terminal") {
                self.timer = CheckTimer::Idle;
            }
            self.switched_notice(&previous, expected);
        } else if self.job == "watch" && msg == "Сеть недоступна · профиль сохранён" {
            // Periodic offline ticks should not interrupt the user every 15 seconds.
            self.status = msg.to_owned();
            self.progress = -1;
            self.revision = self.revision.wrapping_add(1);
        } else if s.starts_with("-1\n") {
            support::failure(msg);
            #[cfg(feature = "terminal")]
            if self.terminal.enabled {
                self.status = msg.to_owned();
                self.progress = -1;
            }
            // A worker report ends with an empty data row and the clock.
            // Locally generated errors may contain additional lines of text.
            let details = s.strip_prefix("-1\n").unwrap_or(msg);
            let details = details.rsplit_once("\n\n")
                .filter(|(_, stamp)| {
                    stamp.len() == 14 && stamp.bytes().zip(b"00.00 00:00:00").all(|(c, mask)| {
                        if *mask == b'0' { c.is_ascii_digit() } else { c == *mask }
                    })
                })
                .map_or(details, |(text, _)| text).trim_end();
            self.inform("замена не выполнена", "ошибка проверки", details, 5500);
        } else if msg == "ожидание замены" {
            support::event("ожидание подтверждения");
        } else if msg == "лучшей замены нет" {
            support::event("лучшей замены нет");
        } else if matches!(msg, "сбой изменился · профиль сохранён" | "соединение восстановилось") {
            let changed=msg.starts_with("сбой");
            if changed {support::event("сбой изменился · профиль сохранён")} else {support::event("соединение восстановилось")}
            self.accept_queued=None;
            if self.notice_offer.take().is_some() {
                self.notice=None;
                self.toast=false;
                self.until=None;
            }
            #[cfg(feature="terminal")]
            { self.terminal.controls.offer=None; }
            self.revision=self.revision.wrapping_add(1);
            self.status=msg.into();
            if self.job != "accept" {
                return;
            }
            self.inform(
                if changed {"замена отменена"}else{"замена не требуется"},
                if changed {"сбой изменился"} else {"соединение восстановилось"},
                "текущий профиль сохранён",
                4000,
            );
        }
    }
    fn apply_watch_sample(&mut self, sample: &str) {
        let name = sample.lines().nth(2).and_then(|row| row.split('|').next());
        if name == Some(self.alt.as_str()) && self.data[0].len() > 1 {
            if cancelled().is_ok() {
                if let Some(message) = sample.lines().nth(1) {
                    self.status = message.into();
                    self.revision = self.revision.wrapping_add(1);
                }
            }
            return;
        }
        self.apply(sample);
        if !cfg!(feature = "terminal") {
            self.timer = CheckTimer::Idle;
        }
    }
    fn drain_watch(&mut self) {
        let sample = mailbox(&WATCH_SAMPLE).take();
        if self.search.enabled {
            if let Some(s) = sample {
                self.apply_watch_sample(&s);
            }
        }
        let s = std::mem::take(&mut *mailbox(&STATUS));
        if self.search.enabled || matches!(s.lines().next(), Some("-1" | "98" | "99")) {
            self.watch_message(&s);
        }
    }
    fn poll_watch(&mut self) {
        self.drain_watch();
        if let Some(job)=self.work.take_if(|job|job.is_finished()) {
            let result=job.join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("проверка прервана")));
            self.drain_watch();
            let already_reported = self.watch_failed;
            self.watch_failed |= result.is_err();
            if self.watch_failed || !self.search.enabled || self.search.auto || cancelled().is_err() {
                self.accept_queued = None;
            }
            if self.notice_offer.is_some() && self.notice_offer != search::pending_ticket() {
                self.notice_offer = None;
            }
            support::outcome(
                &self.job,
                !self.watch_failed,
                self.operation_started.elapsed(),
            );
            if let Err(e) = result {
                let details = format!("{e:#}");
                log(home().join("watch.log"), &details);
                #[cfg(feature = "terminal")]
                if self.terminal.enabled {
                    self.status = details.clone();
                    self.progress = -1;
                }
                if e.is::<cancel::Cancelled>() {
                    self.status = "Подбор отменён".into();
                } else if !already_reported && self.search.enabled {
                    self.watch_message(&format!("-1\n{details}"));
                }
            }
            if let Ok(p) = Profile::load() {
                self.profile = p;
                if self.alt != short(&self.profile.alt) {
                    self.restore_measurement(Self::saved_measurements());
                }
            }
            if self.watch_failed || self.job == "accept" || self.search.auto {
                self.record_state();
            }
            #[cfg(feature = "terminal")]
            if self.terminal.enabled {
                self.refresh_running_state();
            }
            self.job.clear();
            self.revision = self.revision.wrapping_add(1);
        }
    }
}
#[test]
#[cfg(feature = "terminal")]
fn watch_allows_only_one_confirmation_and_keeps_mode_controls_locked() {
    let mut a = App::new(false);
    a.terminal.enabled = true;
    a.terminal.controls.offer = Some(search::OfferTicket::preview("ALT7"));
    a.search.enabled = true;
    a.search.auto = false;
    a.work = Some(thread::spawn(|| Ok(())));
    a.job = "watch".into();
    let clickable = |a: &App, id: &str| {
        let mut c = Canvas::scaled(912, 608, 1.);
        assert!(a.offer_row(&mut c, 220));
        c.hits.iter().any(|(_, action)| action == id)
    };
    assert!(clickable(&a, "offer-apply"));
    assert!(!clickable(&a, "offer-decline"));
    for action in ["mode-manual", "mode-auto", "swap-mode", "offer-decline"] {
        assert!(a.action_blocked(action));
    }
    a.accept_queued = a.terminal.controls.offer.clone();
    assert!(!clickable(&a, "offer-apply"));
    a.terminal.controls.offer = Some(search::OfferTicket::preview("ALT9"));
    assert!(!clickable(&a, "offer-apply"));
    assert_eq!(a.accept_queued.take().unwrap().name, "ALT7");
    a.job = "accept".into();
    assert!(!clickable(&a, "offer-apply"));
    a.work.take().unwrap().join().unwrap().unwrap();
}

#[test]
fn monitor_updates_main_without_notification() {
    let mut a = App::new(true);
    a.toast = false;
    for sample in ["ALT5|1|145|132|62", "ALT5|1|-1|110|52"] {
        let s = parse(sample);
        let rev = a.report_id;
        a.apply_watch_sample(&search::snapshot("general (ALT5)", &s));
        assert_eq!(a.data, s);
        assert!(a.fresh_measurement && !a.when.is_empty() && !a.toast);
        assert_eq!(a.alt, "ALT5");
        assert_ne!(a.report_id, rev);
    }
}
#[test]
fn monitor_preserves_detail_across_polls_and_restart() {
    let mut a = App::new(true);
    a.profile.alt = "general (ALT7)".into();
    let detail = "100\nготово\nALT7|5|100,120,110,110,130|100,99,98,97,96|60,63,64,65,66\n10:30";
    let monitor = "100\nмониторинг\nALT7|1|-1|98|63\n10:31";
    a.apply(detail);
    let old = a.data.clone();
    let rev = a.report_id;
    a.apply_watch_sample(monitor);
    assert_eq!(a.report_id, rev);
    assert_eq!(a.status, "мониторинг");
    assert_eq!(a.data, old);
    assert_eq!(a.when, "10:30");
    a.restore_measurement([monitor.to_owned(), detail.to_owned(), monitor.to_owned()]);
    assert_eq!(a.data, old);
    assert_eq!(a.when, "10:30");
    a.apply_watch_sample("100\nновый профиль\nALT9|1|130|110|75\n10:32");
    assert_eq!(a.alt, "ALT9");
    assert_eq!(a.data[0], [130]);
}
#[test]
fn compromise_is_informational_and_cancellation_is_not_a_failure() {
    let mut a = App::new(true);
    a.watch_message("100\nтолько вручную · ALT7\n");
    let notice = a.notice.take().unwrap();
    assert!(notice[1].contains("ALT7") && !notice[2].contains("ctrl"));
    assert!(a.accept_queued.is_none());
    a.watch_message("98\nЗавершаю запущенные процессы\n");
    assert_eq!(a.status, "Завершаю запущенные процессы");
    a.watch_message("99\nВосстанавливаю предыдущий профиль\n");
    assert_eq!(a.status, "Восстанавливаю предыдущий профиль");
    a.watch_message("-1\nПодбор отменён\n");
    assert!(a.notice.is_none());
    assert_eq!(a.status, "Подбор отменён");
}
#[test]
fn offline_periodic_checks_do_not_open_repeating_toasts() {
    let mut a=App::new(true);
    a.job="watch".into();
    a.toast=false;
    a.notice=None;
    a.watch_message("-1\nСеть недоступна · профиль сохранён\n");
    assert!(a.watch_failed && !a.toast && a.notice.is_none());
    assert_eq!(a.progress, -1);
}
#[test]
fn changed_outage_discards_old_offer_without_announcing_recovery(){
    let mut a=App::new(true);
    a.job="accept".into();
    a.notice_offer=Some(search::OfferTicket::preview("ALT4"));
    a.accept_queued=a.notice_offer.clone();
    a.watch_message("100\nсбой изменился · профиль сохранён\n");
    assert!(a.notice_offer.is_none() && a.accept_queued.is_none());
    assert_eq!(a.notice.as_ref().unwrap()[1],"сбой изменился");
}
#[test]
fn replacement_notice() {
    let mut a = App::new(true);
    a.look = Look::default();
    a.search = search::Settings {
        width: 2,
        enabled: true,
        auto: false,
    };
    a.watch_message("100\nзамена готова · FAKE TLS AUTO ALT5\n");
    assert!(a.toast && a.notice.as_ref().unwrap()[2].contains("ctrl"));
    let (w, h) = Toast.size();
    let mut c = Canvas::new(w, h);
    a.render(&mut c, Toast);
    c.snap("replacement");
    a.watch_message("100\nALT5 · замена выполнена\nALT5|1|100|100|100");
    assert_eq!(a.alt, "ALT5");
    a.watch_message("-1\nошибка");
    assert!(a.notice.as_ref().unwrap()[0].contains("не выполнена"));
}
#[test]
fn monitoring_alerts_are_passive_and_mode_specific() {
    let mut a = App::new(false);
    for auto in [false, true] {
        a.search = search::Settings {
            width: 2,
            enabled: true,
            auto,
        };
        a.visible = false;
        a.toast = false;
        a.notice = None;
        a.job = "watch".into();
        for line in [
            "ожидание замены",
            "соединение восстановилось",
            "лучшей замены нет",
            "подбор",
            "",
        ] {
            a.watch_message(&format!("100\n{line}\n"));
            assert!(!a.visible && !a.toast && a.notice.is_none());
        }
        let manual = "100\nзамена готова · FAKE TLS AUTO ALT12\n";
        let automatic = "90\nнайдена замена · FAKE TLS AUTO ALT12\n";
        a.watch_message(if auto { manual } else { automatic });
        assert!(a.notice.is_none());
        let before = Instant::now();
        a.watch_message(if auto { automatic } else { manual });
        let duration = ms(if auto { 4500 } else { 8500 });
        assert!((before + duration..=Instant::now() + duration).contains(&a.until.unwrap()));
        assert!(a.toast && !a.visible);
        let notice = a.notice.as_ref().unwrap();
        assert!(notice[0].contains("сетью") && notice[1].contains("FAKE TLS AUTO ALT12"));
        assert_eq!(notice[2].contains("ctrl + alt + L"), !auto);
        assert_eq!(notice[2].contains("автозамена"), auto);
        #[cfg(feature = "terminal")]
        {
            a.terminal.enabled = true;
            a.terminal.color = WHITE;
            a.look.art = 1;
            a.art_time = 0.5;
            for scale in [1., 1.25, 1.5, 1.75, 2.] {
                let mut c = Canvas::scaled(448, 224, scale);
                a.render(&mut c, Toast);
                assert!(c.hit(146, 110).is_empty());
                assert!(!c.hits.iter().any(|(_, id)| id == "open"));
                assert!(c.clipped.is_empty(), "scale={scale}: {:?}", c.clipped);
                if scale == 1.0 {
                    fs::create_dir_all("target").unwrap();
                    c.terminal_capture(if auto { "offer-auto" } else { "offer-manual" });
                }
            }
        }
        a.until = Some(Instant::now());
        a.job.clear();
        a.poll();
        assert!(!a.toast && !a.visible && a.notice.is_none());
        a.job = "accept".into();
        a.watch_message("100\nсоединение восстановилось\n");
        assert!(!a.visible && a.notice.as_ref().unwrap()[0].contains("не требуется"));
        a.watch_message("100\nALT5 · замена выполнена\nALT5|1|122|140|76");
        assert!(a.toast && !a.visible && a.alt == "ALT5");
        a.watch_message("-1\nошибка проверки\n");
        assert!(a.toast && !a.visible && a.notice.as_ref().unwrap()[0].contains("не выполнена"));
    }
}
