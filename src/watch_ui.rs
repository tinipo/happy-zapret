// Search progress may overwrite STATUS before the next UI tick.
static WATCH_SAMPLE: Mutex<Option<String>> = Mutex::new(None);
fn configure_watch(cfg: search::Settings) -> bool {
    let h = tray();
    let mode = if !cfg.enabled {
        0
    } else if cfg.auto {
        2
    } else {
        1
    };
    !h.is_null() && unsafe { SendMessageW(h, WM_APP + 4, mode, 0) != 0 }
}
impl App {
    fn inform(&mut self, title: &str, line: &str, hint: &str, duration: u64) {
        self.notice = Some([title.into(), line.into(), hint.into()]);
        self.toast = true;
        self.until = Some(Instant::now() + ms(duration));
        self.revision = self.revision.wrapping_add(1);
    }
    fn background(&mut self, accept: bool) {
        if accept && self.job == "watch" && search::pending().exists() {
            self.accept_queued = true;
            return;
        }
        if self.setup
            || !self.search.enabled
            || pause_state() != 0
            || self.work.is_some()
            || self.probing.is_some()
        {
            return;
        }
        if accept && (self.search.auto || !search::pending().exists()) {
            return;
        }
        self.job = if accept { "accept" } else { "watch" }.into();
        let _ = fs::remove_file(home().join("cancel"));
        STATUS.lock().unwrap().clear();
        if accept {
            self.inform(
                "проверяю замену",
                "текущий профиль активен",
                "переключение после проверки",
                3500,
            );
        }
        self.work = Some(thread::spawn(move || {
            if accept {
                dispatch("accept")
            } else {
                search::tick(|sample| *WATCH_SAMPLE.lock().unwrap() = Some(sample))
            }
        }));
    }
    fn watch_message(&mut self, s: &str) {
        let msg = s.lines().nth(1).unwrap_or_default();
        if let Some(name) = msg.strip_prefix("замена готова · ") {
            self.inform(
                "обнаружены проблемы",
                &format!("подобран {name}"),
                "ctrl + alt + L · применить в течение 15 минут",
                8500,
            );
        } else if let Some(name) = msg.strip_prefix("найдена замена · ") {
            self.inform(
                "обнаружены проблемы",
                &format!("подобран {name}"),
                "автоматическая замена профиля",
                4500,
            );
        } else if msg.ends_with(" · замена выполнена") {
            self.apply(s);
            self.timer = CheckTimer::Idle;
            self.inform(
                "замена выполнена",
                &self.alt.clone(),
                "новый профиль прошёл проверку",
                3800,
            );
        } else if s.starts_with("-1\n") {
            self.inform("замена не выполнена", "ошибка проверки", msg, 5500);
        } else if self.job == "accept" && msg == "соединение восстановилось"
        {
            self.inform(
                "замена не требуется",
                "соединение восстановилось",
                "текущий профиль сохранён",
                4000,
            );
        }
    }
    fn apply_watch_sample(&mut self, sample: &str) {
        self.apply(sample);
        self.timer = CheckTimer::Idle;
    }
    fn drain_watch(&mut self) {
        let sample = WATCH_SAMPLE.lock().unwrap().take();
        if self.search.enabled {
            if let Some(s) = sample {
                self.apply_watch_sample(&s);
            }
        }
        let s = std::mem::take(&mut *STATUS.lock().unwrap());
        if self.search.enabled {
            self.watch_message(&s);
        }
    }
    fn poll_watch(&mut self) {
        self.drain_watch();
        if self.work.as_ref().is_some_and(|job| job.is_finished()) {
            let result = self
                .work
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("проверка прервана")));
            self.drain_watch();
            if let Err(e) = result {
                log(home().join("watch.log"), &e.to_string());
                if self.search.enabled {
                    self.inform(
                        "замена не выполнена",
                        "ошибка проверки",
                        &e.to_string(),
                        5000,
                    )
                }
            }
            if let Ok(p) = Profile::load() {
                self.profile = p;
                self.alt = short(&self.profile.alt).into();
            }
            self.job.clear();
            self.revision = self.revision.wrapping_add(1);
        }
    }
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
