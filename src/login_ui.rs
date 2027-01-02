// Profile verification, local proxy readiness and GitHub have different deadlines.
#[derive(Default)]
struct LoginState {
    started: Option<Instant>,
    proxy: Option<JoinHandle<Option<String>>>,
    lookup: bool,
    notify: bool,
    notice: bool,
}

impl LoginState {
    fn mark(&self, event: &str) {
        if let Some(t) = self.started {
            log(
                home().join("watch.log"),
                &format!("автозапуск +{} мс · {event}", t.elapsed().as_millis()),
            );
        }
    }
}

impl App {
    fn configure_tray(&mut self) -> Result<()> {
        match configure_watch(self.search) {
            Ok(ready) => self.watch_ready(ready),
            Err(e) if self.search.enabled => {
                // A failed timer must not erase the user's preference.
                self.watch_paused = true;
                self.inform(
                    "мониторинг не запущен",
                    &e.to_string(),
                    "откройте приложение снова",
                    6000,
                );
            }
            _ => {}
        }
        self.record_state();
        Ok(())
    }
    fn finish_login(&mut self, fetch: impl FnOnce() -> Result<String> + Send + 'static) {
        if self.job != "startup" || self.work.is_some() {
            return;
        }
        if self.progress != 100 || !self.fresh_measurement {
            self.login.mark("проверка не пройдена");
            return;
        }
        self.login.mark("подключение проверено");
        #[cfg(feature="terminal")]
        if !self.setup && self.terminal.enabled && !self.terminal.offline {
            // Metadata only. Installations always require a separate user action.
            if self.terminal.controls.notify_zap && self.terminal.zap_check.is_none()
                && !self.terminal.controls.signalled_zap {
                self.terminal.controls.signalled_zap = true;
                self.check_zap_version();
            }
            if self.terminal.controls.notify_tg && self.terminal.tg_check.is_none()
                && !self.terminal.controls.signalled_tg {
                self.terminal.controls.signalled_tg = true;
                self.check_tg_version();
            }
        }
        if !self.auto_update || self.setup || self.lookup.is_some() {
            return;
        }
        #[cfg(feature = "terminal")]
        if self.terminal.offline {
            return;
        }
        // Only query release metadata. A hidden startup window may never run an installer.
        self.auto_pending = false;
        #[cfg(feature = "terminal")]
        { self.terminal.update_errors[0] = None; }
        self.login.lookup = true;
        self.lookup = Some(thread::spawn(fetch));
    }
    fn poll_login(&mut self) {
        if let Some(job)=self.login.proxy.take_if(|p| p.is_finished()) {
            let result = job.join().ok().flatten();
            self.tg_status = result.unwrap_or_else(|| "проверка прервана".into());
            self.proxy_fresh = true;
            self.revision = self.revision.wrapping_add(1);
            self.login.mark("проверка TGWSProxy завершена");
        }
        if !self.toast && self.login.notify {
            self.login.notify = false;
            if self.auto_update && !self.visible && self.work.is_none() {
                if let Some(tag) = self.release.clone() {
                    self.inform(
                        "доступно обновление",
                        &format!("happy zapret · {tag}"),
                        "нажмите, чтобы открыть обновления",
                        6000,
                    );
                    self.login.notice = true;
                }
            }
        }
        if !self.toast || self.notice.is_none() {
            self.login.notice = false;
        }
    }
}

#[cfg(test)]
mod login_tests {
    use super::*;
    fn ready() -> App {
        let mut a = App::new(false);
        a.job = "startup".into();
        a.progress = 100;
        a.fresh_measurement = true;
        a.auto_update = true;
        a.visible = false;
        a.toast = true;
        a
    }
    #[test]
    fn only_a_verified_login_checks_for_updates() {
        for (job, progress, fresh, enabled) in [
            ("startup", -1, true, true),
            ("startup", 99, true, true),
            ("startup", 100, false, true),
            ("startup", 100, true, false),
            ("scan", 100, true, true),
            ("check", 100, true, true),
        ] {
            let mut a = ready();
            a.job = job.into();
            a.progress = progress;
            a.fresh_measurement = fresh;
            a.auto_update = enabled;
            a.finish_login(|| panic!("unexpected lookup"));
            assert!(a.lookup.is_none());
        }
        let mut a = ready();
        a.work = Some(thread::spawn(|| Ok(())));
        a.finish_login(|| panic!("premature lookup"));
        assert!(a.lookup.is_none());
        a.work.take().unwrap().join().unwrap().unwrap();
        #[cfg(feature = "terminal")]
        {
            a.terminal.offline = true;
            a.finish_login(|| panic!("offline lookup"));
            assert!(a.lookup.is_none());
        }
    }
    #[test]
    fn slow_proxy_cannot_hold_up_completion_or_spawn_installer() {
        let mut a = ready();
        let (tx, rx) = std::sync::mpsc::channel();
        a.login.proxy = Some(thread::spawn(move || rx.recv().ok()));
        a.auto_pending = true;
        a.finish_login(|| Ok("v99.1.0".into()));
        a.finish_login(|| panic!("duplicate lookup"));
        assert!(a.login.lookup && !a.auto_pending);
        finish_lookup(&mut a);
        assert!(a.login.notify);
        assert_eq!(a.release.as_deref(), Some("v99.1.0"));
        assert!(a.notice.is_none() && a.work.is_none() && a.login.proxy.is_some());
        a.toast = false;
        a.poll_login();
        assert!(a.login.notice && a.toast && a.work.is_none());
        tx.send("ok".into()).unwrap();
        let deadline = Instant::now() + ms(2000);
        while a.login.proxy.is_some() && Instant::now() < deadline {
            a.poll_login();
            thread::yield_now();
        }
        assert!(a.proxy_fresh);
        assert_eq!(a.tg_status, "ok");
    }
    fn finish_lookup(a: &mut App) {
        let deadline = Instant::now() + ms(2000);
        while a.lookup.is_some() && Instant::now() < deadline {
            a.poll();
            thread::yield_now();
        }
        assert!(a.lookup.is_none() && !a.login.lookup && !a.auto_pending);
    }
    #[test]
    fn failed_or_current_lookup_does_not_change_connection_outcome() {
        for result in [Ok(format!("v{VERSION}")), Err(anyhow::anyhow!("timeout"))] {
            let mut a = ready();
            let status = a.status.clone();
            a.finish_login(move || result);
            finish_lookup(&mut a);
            assert!(a.work.is_none() && a.release.is_none() && !a.login.notify);
            assert_eq!(a.status, status);
            assert_eq!(a.progress, 100);
        }
    }
    #[test]
    fn deferred_notice_respects_new_preferences_and_foreground_work() {
        for (visible, enabled) in [(true, true), (false, false)] {
            let mut a = ready();
            a.release = Some("v99.1.0".into());
            a.login.notify = true;
            a.auto_update = enabled;
            a.visible = visible;
            a.toast = false;
            a.poll_login();
            assert!(a.work.is_none() && !a.toast && !a.login.notify);
        }
    }
}
