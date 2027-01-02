static PROXY: Mutex<Option<(String, String)>> = Mutex::new(None);
fn local_proxy() -> Option<String> {
    cancelled().ok()?;
    let local = telegram().unwrap_or_else(|e| e.to_string());
    cancelled().ok()?;
    let _ = atomic(home().join("telegram-status.txt"), &local);
    Some(local)
}
fn test_proxy() {
    let Some(local) = local_proxy() else { return };
    if cancelled().is_err() {return}
    log(
        home().join("watch.log"),
        &format!("TGWSProxy · {local}"),
    );
    *mailbox(&PROXY) = Some((local, format!("v{}", filever(&tgpath()))))
}
// The UI may consume STATUS while the worker is still running. Apply the
// timer only to the exact completed command, using its own terminal report.
fn control_timer(
    job: &str,
    run: impl FnOnce(&str) -> Result<(i32, String)>,
    running: impl FnOnce() -> Result<bool>,
    set: impl FnOnce(usize) -> Result<()>,
) -> Result<()> {
    let (command, minutes) = match job {
        "pause5" => ("pause", Some(5)),
        "pause15" => ("pause", Some(15)),
        "pause30" => ("pause", Some(30)),
        "pause99" => ("pause", Some(99)),
        "resume" => ("resume", Some(0)),
        "restart" => ("restart", None),
        _ => bail!("Неизвестная команда управления zapret"),
    };
    let (code, message) = run(command)?;
    if code != 100 {
        ensure!(!message.trim().is_empty(), "Задача не подтверждена");
        bail!("{message}");
    }
    let live = running()?;
    if command == "pause" {
        ensure!(!live, "zapret продолжает работать · пауза не включена");
    } else {
        ensure!(live, "После запуска zapret не найден · проверьте журнал");
    }
    if let Some(minutes) = minutes {
        set(minutes)?;
    }
    Ok(())
}
#[test]
fn pause_timer_requires_success_and_confirmed_state() -> Result<()> {
    for (job, command, timer) in [
        ("pause5", "pause", Some(5)),
        ("pause15", "pause", Some(15)),
        ("pause30", "pause", Some(30)),
        ("pause99", "pause", Some(99)),
        ("resume", "resume", Some(0)),
        ("restart", "restart", None),
    ] {
        for code in [-1, 0, 98, 101] {
            let err = control_timer(
                job,
                |_| Ok((code, "ошибка операции".into())),
                || panic!("failed command must not inspect processes"),
                |_| panic!("failed command must not change pause state"),
            ).unwrap_err();
            assert_eq!(err.to_string(), "ошибка операции");
        }
        let success = |requested: &str| {
            assert_eq!(requested, command);
            Ok((100, "готово".into()))
        };
        assert!(control_timer(job, success, || Ok(command == "pause"), |_| {
            panic!("process state conflicts with the report")
        }).is_err());
        assert!(control_timer(job, success, || bail!("нет снимка"), |_| {
            panic!("unknown process state")
        }).is_err());
        let mut applied = None;
        control_timer(job, success, || Ok(command != "pause"), |value| {
            applied = Some(value);
            Ok(())
        })?;
        assert_eq!(applied, timer);
    }
    Ok(())
}
fn open(url: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: the shell consumes both terminated UTF-16 strings during the call.
    unsafe {
        ShellExecuteW(
            null_mut(),
            w("open").as_ptr(),
            w(url).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}
fn filepicker(h: HWND) -> Option<P> {
    // SAFETY: the double-NUL filter and writable path buffer live through
    // the modal call. The structure and buffer sizes use the required units.
    unsafe {
        let mut b = [0u16; 4096];
        let mut d = OPENFILENAMEW::default();
        let filter = w("Установщик\0*.exe\0");
        d.lStructSize = u32::try_from(size_of_val(&d)).ok()?;
        d.hwndOwner = h;
        d.lpstrFilter = filter.as_ptr();
        d.lpstrFile = b.as_mut_ptr();
        d.nMaxFile = u32::try_from(b.len()).ok()?;
        d.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
        (GetOpenFileNameW(&mut d) != 0).then(|| P::from(string(&b)))
    }
}
fn folder(h: HWND) -> Option<P> {
    // SAFETY: title lives through browsing. The path buffer exceeds MAX_PATH
    // and the shell-allocated item list is released after path conversion.
    unsafe {
        let title = w("Выберите папку zapret или bin");
        let d = BROWSEINFOW {
            hwndOwner: h,
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
            lpszTitle: title.as_ptr(),
            ..Default::default()
        };
        let pid = SHBrowseForFolderW(&d);
        if pid.is_null() {
            return None;
        }
        let mut b = [0; 4096];
        let ok = SHGetPathFromIDListW(pid, b.as_mut_ptr());
        CoTaskMemFree(pid.cast());
        (ok != 0).then(|| P::from(string(&b)))
    }
}
fn paste(h: HWND) -> String {
    // SAFETY: the clipboard owns CF_UNICODETEXT. While open and locked we
    // copy at most 128 complete UTF-16 units from its allocation, then unlock.
    unsafe {
        use windows_sys::Win32::System::{DataExchange::*, Memory::*};
        let mut s = String::new();
        if OpenClipboard(h) != 0 {
            let b = GetClipboardData(13);
            if !b.is_null() {
                let p = GlobalLock(b);
                if !p.is_null() {
                    let units = (GlobalSize(b) / size_of::<u16>()).min(128);
                    if units > 0 && p.cast::<u16>().is_aligned() {
                        s = string(std::slice::from_raw_parts(p.cast(), units));
                    }
                    GlobalUnlock(b);
                }
            }
            CloseClipboard();
        }
        s.trim().into()
    }
}
impl App {
    fn launch(&mut self, job: &str) {
        self.launch_with_proxy(job, true)
    }
    fn launch_with_proxy(&mut self, job: &str, proxy_enabled: bool) {
        #[cfg(feature = "terminal")]
        if self.terminal.offline {
            self.terminal.offline_notice();
            return;
        }
        if self.work.is_some() {
            return;
        }
        if matches!(job, "proxyrestart" | "update-tg") && self.login.proxy.is_some() {
            self.inform("TGWSProxy", "идёт проверка порта", "повторите после завершения", 3000);
            return;
        }
        self.login.notify = false;
        self.notice = None;
        #[cfg(feature = "terminal")]
        {
            self.terminal.pending = None;
        }
        if !cfg!(feature = "terminal") {
            self.timer = CheckTimer::Idle;
        }
        self.fresh_measurement = false;
        self.proxy_fresh = !proxy_enabled;
        if !proxy_enabled {
            self.tg_status = "автозапуск выключен".into();
        }
        if pause_state() != 0
            && !matches!(
                job,
                "resume" | "self" | "update-tg" | "proxyrestart" | "clear_pool" | "install"
            )
        {
            support::event("операция пропущена · пауза");
            self.status = "Пауза · возобновите zapret в трее".into();
            self.progress = -1;
            self.toast = true;
            self.until = Instant::now().checked_add(ms(2000));
            return;
        }
        if !self.setup && !matches!(job, "self" | "latest" | "update-tg" | "clear_pool" | "proxyrestart") {
            if let Err(error) = active(&self.profile.root) {
                support::event("не удалось определить запущенный профиль");
                support::failure(&format!("{error:#}"));
                self.status = format!("Не удалось проверить состояние zapret · {error:#}");
                self.progress = -1;
                self.toast = true;
                self.until = Instant::now().checked_add(ms(2000));
                #[cfg(feature = "terminal")]
                {
                    self.terminal.unknown = true;
                    self.terminal.stopped = false;
                }
                return;
            }
        }
        if let Err(e) = cancel::begin() {
            support::failure(&format!("{e:#}"));
            self.progress = -1;
            self.status = format!("{e:#}");
            return;
        }
        if matches!(job, "startup" | "check" | "scan" | "connected" | "quick") || profile_id(job) {
            self.timer = CheckTimer::Running(Instant::now());
        }
        self.job = job.into();
        self.operation_started = Instant::now();
        support::job(job);

        self.progress = 1;
        self.status = "Подготовка…".into();
        self.until = None;
        self.toast = !self.setup && !matches!(job, "self" | "update-tg")
            && !(job == "latest" && self.page == Updates);
        *mailbox(&STATUS) = String::new();
        let auto = self.auto;
        let tg = self.tg;
        let src = if same(&P::from(&self.choice), &self.profile.root) && !self.choice.is_empty() {
            "/keep".to_owned()
        } else {
            self.choice.clone()
        };
        let login_proxy = job == "startup" && proxy_enabled && self.login.proxy.is_none();
        let proxy_enabled = proxy_enabled && !login_proxy && self.login.proxy.is_none();
        let job = job.to_string();
        let root = self.profile.root.clone();
        let expected = self.release.clone();
        #[cfg(feature = "terminal")]
        let expected_tg = self.terminal.upgrade_tg.clone();
        self.work = Some(thread::spawn(move || match job.as_str() {
            "install" => wizard(&src, auto, tg),
            "self" => update_app(&expected.context("Проверьте версию")?),
            #[cfg(feature = "terminal")]
            "update-tg" => update_tg(&expected_tg.context("Проверьте версию TGWSProxy")?),
            "proxyrestart" => restart_proxy(),
            "restart" | "resume" | "pause5" | "pause15" | "pause30" | "pause99" =>
                control_timer(&job, dispatch_result, || Ok(active(&root)?.is_some()), set_pause),
            "clear_pool" => dispatch("clear_pool"),
            _ => {
                let proxy = (proxy_enabled && job != "latest").then(||thread::spawn(test_proxy));
                let res = (|| -> Result<()> {
                    if job == "latest" {
                        report(12, "Проверяю релизы Flowseal", "");
                        let (v, digest) = latest()?;
                        if !newer(&v, &version(&root)) {
                            report(100, "Установлена актуальная версия", "");
                        } else if ask(&format!("Установить zapret {v} и проверить соединение? Профиль перезапустится, связь может ненадолго прерваться.")) {
                            dispatch(&format!("update {v} {digest}"))?
                        } else {
                            report(100, ZAP_DECLINED, "");
                        }
                        Ok(())
                    } else {
                        let mode = match job.as_str() {
                            "check" => "current",
                            "startup" => "check",
                            other => other,
                        };
                        #[cfg(feature = "terminal")]
                        {
                            if same(&env::current_exe()?, &exe()) {
                                dispatch(mode)
                            } else {
                                dispatch_search(mode, &root)
                            }
                        }
                        #[cfg(not(feature = "terminal"))]
                        {
                            dispatch(mode)
                        }
                    }
                })();
                if let Some(proxy) = proxy {
                    let _ = proxy.join();
                }
                res
            }
        }));
        if self.job == "startup" {
            self.login.mark("проверка передана в фоновый поток");
        }
        if login_proxy {
            self.login.proxy = Some(thread::spawn(local_proxy));
        }
    }
    fn finished_result(&mut self, result: Result<()>, terminal: &str) -> Result<()> {
        // The last report can arrive between the first poll and join, including
        // when dispatch itself returns an error.
        if !terminal.is_empty() {
            self.apply(terminal);
        }
        result?;
        ensure!(self.progress >= 0, "{}", self.status);
        Ok(())
    }
    fn saved_measurements() -> impl Iterator<Item = String> {
        Self::measurement_files(&home(), &vault()).into_iter().map(read)
    }

    fn measurement_files(user: &Path, install: &Path) -> Vec<P> {
        let changed = fs::metadata(install.join("settings-changed")).and_then(|m| m.modified()).ok();
        let mut files: Vec<_> = [
            user.join("rust-result.txt"),
            install.join("result.txt"),
            user.join("monitor-result.txt"),
        ]
        .into_iter()
        .filter_map(|path| {
            let metadata = fs::symlink_metadata(&path).ok()?;
            // One short report, never a log or an arbitrary redirected file.
            if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 || metadata.len() > 64 * 1024 {
                return None;
            }
            let written = metadata.modified().ok()?;
            changed.is_none_or(|t| written > t).then_some((written, path))
        })
        .collect();
        files.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        files.into_iter().map(|(_, p)| p).collect()
    }
    fn drain_proxy_result(&mut self, slot: &Mutex<Option<(String, String)>>) {
        if let Some((status, version)) = mailbox(slot).take() {
            self.revision = self.revision.wrapping_add(1);
            self.proxy_fresh = true;
            self.tg_status = status;
            self.tg_version = version;
        }
    }
    fn restore_measurement(&mut self, reports: impl IntoIterator<Item = String>) {
        // A live scan can leave the last candidate's numbers on screen. Only a
        // completed measurement of the actual profile can replace that preview.
        self.alt = short(&self.profile.alt).into();
        self.data = Default::default();
        self.when.clear();
        self.fresh_measurement = false;
        self.report_id = self.report_id.wrapping_add(1);
        self.reveal = Instant::now();
        let mut have_sample = false;
        for report in reports {
            let mut lines = report.lines();
            if lines.next() != Some("100") {
                continue;
            }
            let Some(row) = lines.nth(1) else { continue };
            let Some(when) = lines.next().filter(|s| !s.is_empty()) else { continue };
            let mut fields = row.split('|');
            if fields.next() != Some(self.alt.as_str()) {
                continue;
            }
            let count = fields.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            let data = parse(row);
            if (1..=20).contains(&count) && data[..3].iter().all(|v| v.len() == count) {
                if count == 1 && have_sample {
                    continue;
                }
                self.data = data;
                self.when = when.into();
                if count > 1 { break; }
                have_sample = true;
            }
        }
    }
    fn recover_after_error(&mut self) {
        if self.setup || matches!(self.job.as_str(), "self" | "proxyrestart" | "clear_pool" | "update-tg") {
            return;
        }
        let verified = Profile::load().is_ok_and(|mut p| {
            let running = active(&p.root).ok().flatten();
            let verified = running.is_some()
                && p.detect().is_ok()
                && active(&p.root).ok().flatten() == running;
            self.profile = p;
            #[cfg(feature = "terminal")]
            self.sync_zap_version(version(&self.profile.root));
            #[cfg(not(feature = "terminal"))]
            { self.version = version(&self.profile.root); }
            verified
        });
        self.restore_measurement(Self::saved_measurements().filter(|_| verified));
    }
    fn poll(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if let Some(probe) = self.probing.take_if(|t| t.is_finished()) {
            self.diag = probe.join().unwrap_or_default();
        }
        if let Some(lookup) = self.lookup.take_if(|job| job.is_finished()) {
            let login = std::mem::take(&mut self.login.lookup);
            if login {
                self.login.mark("получен результат проверки обновлений");
            }
            match lookup.join() {
                Ok(Ok(tag)) => {
                    #[cfg(not(test))]
                    log(
                        home().join("watch.log"),
                        &format!("Версия happy zapret на GitHub · {tag}"),
                    );
                    self.release = available(&tag);
                    if login && self.auto_update && self.release.is_some() && self.work.is_none() {
                        self.login.notify = true;
                    }
                    #[cfg(feature = "terminal")]
                    {
                        self.terminal.app_status = self
                            .release
                            .as_ref()
                            .map(|v| format!("доступна {v}"))
                            .unwrap_or_else(|| "актуально".into());
                    }
                    if !cfg!(feature = "terminal")
                        && self.page == Updates
                        && self.work.is_none()
                    {
                        self.status = self
                            .release
                            .as_ref()
                            .map(|v| format!("Доступна {v} · настройки и профиль сохранятся"))
                            .unwrap_or_else(|| "Установлена актуальная версия".into());
                    }
                }
                failure => {
                    self.release = None;
                    self.auto_pending = false;
                    #[cfg(feature = "terminal")]
                    {
                        self.terminal.app_status = self.terminal.failure(0, failure);
                    }
                    #[cfg(not(feature = "terminal"))]
                    let _ = failure;
                    if !cfg!(feature = "terminal")
                        && self.page == Updates
                        && self.work.is_none()
                    {
                        self.status = "Нет связи или доступа к релизам GitHub".into();
                    }
                    #[cfg(not(test))]
                    log(
                        home().join("watch.log"),
                        "Не удалось проверить версию happy zapret на GitHub",
                    );
                }
            }
        }
        if self.auto_pending && self.lookup.is_none() {
            self.auto_pending = false;
            if !cfg!(feature = "terminal") && self.auto_update
                && self.release.is_some()
                && self.visible
                && matches!(self.page, Main | Compact)
                && self.work.is_none()
                && self.probing.is_none()
                && pause_state() == 0
            {
                self.page = Updates;
                self.launch("self");
            }
        }
        if matches!(self.job.as_str(),"watch"|"accept"){
            self.poll_watch()
        }else if self.work.is_some() {
            let s = std::mem::take(&mut *mailbox(&STATUS));
            if !s.is_empty() && (self.status != "Отменяю проверку" || s.lines().next().is_some_and(|n| matches!(n, "-1" | "98" | "99" | "100"))) {
                self.apply(&s)
            }
            self.drain_proxy_result(&PROXY);
            if let Some(job)=self.work.take_if(|job|job.is_finished()) {
                self.timer.stop();
                let result = job.join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Ошибка фоновой операции")));
                // The proxy thread can publish its result between the poll above
                // and the outer worker finishing. Never show it in a later job.
                self.drain_proxy_result(&PROXY);
                let terminal = std::mem::take(&mut *mailbox(&STATUS));
                let result = self.finished_result(result, &terminal);
                support::outcome(&self.job, result.is_ok(), self.operation_started.elapsed());
                match result {
                    Err(e) => {
                        support::failure(&format!("{e:#}"));
                        self.progress = -1;
                        self.status = format!("{e:#}");
                        self.recover_after_error();
                        if self.job == "self" {
                            self.release = None;
                        }
                        log(home().join("watch.log"), &self.status)
                    }
                    Ok(()) => {
                        if self.fresh_measurement {
                            support::samples("проверка", &self.alt, &self.data);
                        }
                        if let Ok(p) = Profile::load() {
                            #[cfg(feature="terminal")]
                            let changed=self.job=="service-ui" && (self.profile.root!=p.root || self.terminal.controls.hosts_changed);
                            #[cfg(not(feature="terminal"))]
                            let changed=false;
                            self.profile = p;
                            #[cfg(feature = "terminal")]
                            self.sync_zap_version(version(&self.profile.root));
                            #[cfg(not(feature = "terminal"))]
                            { self.version = version(&self.profile.root); }
                            if changed || self.alt != short(&self.profile.alt) {
                                self.restore_measurement(std::iter::empty());
                                if changed {self.timer=CheckTimer::Idle;}
                            }
                        }
                        if self.job == "proxyrestart" {
                            self.tg_status = read(home().join("telegram-status.txt"));
                        }
                        if self.job == "install" {
                            self.installed = true;
                            self.setup_proxy = tgpath().is_file();
                            self.choice = self.profile.root.display().to_string()
                        }
                    }
                }
                #[cfg(feature = "terminal")]
                if self.terminal.enabled {
                    self.finish_component_update();
                    self.refresh_running_state();
                    self.refresh_selection_pool();
                    if self.job=="service-ui" { self.service_finished(); }
                    else if self.page==Service && !self.terminal.offline && !cfg!(test) {
                        self.terminal.controls.inspect(self.profile.root.clone());
                    }
                    if self.progress < 0 && self.status.contains("ошибка восстановления")
                    {
                        self.terminal.show_error(self.status.clone());
                    }
                }
                self.until = Instant::now().checked_add(ms(2000));
                self.finish_login(latest_app_tag);
                self.job.clear();
            }
        }
        if self.until.is_some_and(|x| Instant::now() >= x) {
            self.toast = false;
            self.notice=None;
            self.until = None
        }
        self.poll_login();
    }
    fn choose(&mut self, mut p: P) -> Result<()> {
        if p.ends_with("bin") {
            p.pop();
        }
        safe(&p)?;
        if let Err(reason) = validated_profiles(&p) {
            // Report the missing component when the selected folder is a
            // distribution, instead of treating it as a parent directory.
            if p.join("service.bat").try_exists()? || p.join("bin").try_exists()? {
                return Err(reason);
            }
            let mut selected = None;
            for entry in fs::read_dir(&p)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() && valid(&entry.path()) {
                    ensure!(selected.is_none(), "Найдено несколько сборок. Выберите одну из них");
                    selected = Some(entry.path());
                }
            }
            p = selected.context("Выберите папку со сборкой zapret или её каталог bin")?;
        }
        self.choice = p.display().to_string();
        if self.setup {
            self.page = Setup
        } else {
            self.page = Main;
            if !same(&p, &self.profile.root) {
                self.launch(&format!("import:{}", self.choice))
            }
        }
        Ok(())
    }
    fn act(&mut self, h: HWND, id: &str) -> Result<bool> {
        #[cfg(feature = "terminal")]
        if self.toast_page(id) {
            return Ok(false);
        }
        #[cfg(feature = "motion-preview")]
        if MOTION_PREVIEW {
            if let Some(exit) = self.preview_action(id)? {
                self.revision = self.revision.wrapping_add(1);
                return Ok(exit);
            }
        }
        #[cfg(feature = "terminal")]
        if self.terminal.offline && !offline_action(id) {
            self.terminal.offline_notice();
            return Ok(false);
        }
        if self.action_blocked(id) {
            return Ok(false);
        }
        #[cfg(feature = "terminal")]
        if self.terminal.enabled && self.terminal_action(h, id)? {
            return Ok(false);
        }
        match id {
            "threads1"|"threads2"|"threads4"=>{
                let mut next=self.search;
                next.width=id[7..].parse()?;
                next.save()?;
                self.search=next;
            }
            "width"|"watch-toggle"|"swap-mode"|"mode-off"|"mode-manual"|"mode-auto"=>{
                let mut next=self.search;
                match id {
                    "width"=>next.cycle(),
                    "watch-toggle"=>next.enabled = !next.enabled,
                    "mode-off"=>next.enabled=false,
                    "mode-auto"|"mode-manual"=>{ next.enabled=true; next.auto=id=="mode-auto"; }
                    _=>next.auto = !next.auto,
                }
                if next.enabled && next.auto && !(self.search.enabled && self.search.auto)
                    && !ask("Включить автоматическую замену? После предупреждения приложение сможет поменять профиль без нажатия клавиш. Во время игры возможен обрыв связи.") { return Ok(false); }
                let ready = configure_watch(next)?;
                if let Err(e)=next.save(){let _=configure_watch(self.search);return Err(e)}
                let changed=next.enabled!=self.search.enabled || next.auto!=self.search.auto;
                self.search=next;
                if changed {
                    self.accept_queued=None;
                    self.notice_offer=None;
                    #[cfg(feature = "terminal")]
                    {self.terminal.controls.offer=None;}
                    search::expire_offer()?;
                }
                self.watch_ready(ready);
                self.record_state();
                if ready && next.enabled && active(&self.profile.root).ok().flatten().is_some_and(|pid|!isolate::managed(pid)){self.inform("нужен перезапуск zapret","для изоляции профилей","трей → сервис → перезапустить zapret",8000);}
                if !next.enabled && matches!(self.job.as_str(),"watch"|"accept") {
                    atomic(home().join("cancel"),"1")?;
                    self.accept_queued = None;
                    self.status = "Отменяю проверку".into();
                }
            }
            "quick" => {
                if ask("Проверить текущий профиль и до двух кандидатов? Связь может прерваться.")
                {
                    self.launch(id)
                }
            }
            "pause5" | "pause15" | "pause30" | "pause99" | "restart" | "resume"
            | "proxyrestart" => self.launch(id),
            x if profile_id(x) => self.launch(x),
            "exit" => {
                if matches!(pause_state(), 5 | 15 | 30)
                    && !ask("Выход отменит таймер возобновления zapret. Выйти?")
                {
                    return Ok(false);
                }
                if self.work.is_none() {
                    stop_tray();
                    return Ok(true);
                }
                self.visible = true
            }
            "close" if self.job == "self" => {}
            "close" => match self.page {
                Setup => return Ok(self.work.is_none()),
                Main | Compact => self.visible = false,
                Details if self.selected.is_some() => {
                    self.selected = None;
                    self.page = Table
                }
                _ => self.page = if self.setup { Setup } else { self.home_page() },
            },
            // SAFETY: h is the application window handling this action.
            "min" => unsafe {
                ShowWindow(h, SW_MINIMIZE);
            },
            "open" => {
                if self.login.notice && self.notice.is_some() {
                    #[cfg(feature = "terminal")]
                    {
                        self.terminal.message = None;
                        self.terminal.zoom = false;
                        self.terminal.controls.trail.clear();
                    }
                    self.page = Updates;
                    self.login.notice = false;
                }
                self.notice=None;
                self.visible = true;
                self.toast = false;
                // SAFETY: restore the same window that dispatched this action.
                unsafe {
                    ShowWindow(h, SW_RESTORE);
                    SetForegroundWindow(h);
                }
            }
            "dismiss" => {self.toast=false;self.notice=None},
            "later" => self.release = None,
            "settings" | "sample" | "bg-blur" | "bg-black" | "defaults" | "opacity+"
            | "opacity-" | "blur-" | "blur+" | "motion" | "art-motion" | "compact" | "expand" | "art0" | "art1" | "art2"
            | "art3" | "tg_start" | "auto_update" => self.style_action(id)?,
            "auto" => {
                if !self.setup {
                    autostart(!self.auto)?
                }
                self.auto = !self.auto
            }
            "proxy" => self.tg = !self.tg,
            "install" => {
                if self.installed {
                    Command::new(exe()).arg("/welcome").current_dir(vault()).spawn()?;
                    return Ok(true);
                } else {
                    self.launch("install")
                }
            }
            "folders" => {
                self.offset = 0;
                self.dirs = discover();
                self.page = Folders
            }
            "browse" => {
                if let Some(p) = folder(h) {
                    self.choose(p)?
                }
            }
            "download" => {
                self.choice.clear();
                self.page = Setup
            }
            "tg" => open("https://github.com/Flowseal/tg-ws-proxy/releases/latest"),
            "root" => open(&self.profile.root),
            "log" => {
                Command::new(sys("notepad.exe"))
                    .arg(home().join("watch.log"))
                    .spawn()?;
            }
            "cancel" => {
                atomic(home().join("cancel"), "cancel")?;
                self.accept_queued = None;
                self.status = "Отменяю проверку".into()
            }
            "details" => {
                self.pool=Pool::load(&profiles(&self.profile.root));
                self.selected = None;
                self.page = Details
            }
            "history" => self.table(),
            "prevrows" => self.offset = self.offset.saturating_sub(PROFILE_ROWS),
            "nextrows" => {
                self.offset =
                    self.offset.saturating_add(PROFILE_ROWS).min(self.rows.len().saturating_sub(PROFILE_ROWS))
            }
            "diag" => {
                self.selected = None;
                self.page = Diag
            }
            "diagnose" if self.probing.is_none() => {
                self.diag = Default::default();
                self.probing = Some(thread::spawn(diagnostics::run));
            }
            "tails" => self.tails = !self.tails,
            x if x.starts_with("row") => {
                let i = x[3..].parse::<usize>()?;
                ensure!(i < self.rows.len(), "Результаты изменились. Выберите строку ещё раз");
                self.selected = Some(i);
                self.page = Details
            }
            "updates" => {
                self.page = Updates;
                #[cfg(feature="terminal")]
                if self.terminal.enabled {return Ok(false)}
                self.status = self
                    .release
                    .as_ref()
                    .map(|v| format!("Доступна {v} · настройки и профиль сохранятся"))
                    .unwrap_or_else(|| {
                        if self.lookup.is_some() {
                            "Проверяю версию…".into()
                        } else {
                            "Проверить наличие новой версии на GitHub".into()
                        }
                    })
            }
            "releases" => open(RELEASES),
            "paste" => {
                let hash = paste(h);
                ensure!(
                    hash.len() == 64 && hash.bytes().all(|x| x.is_ascii_hexdigit()),
                    "Скопируйте 64 символа SHA-256"
                );
                self.hash = hash
            }
            "local" => {
                ensure!(!self.hash.is_empty(), "Сначала вставьте SHA-256 из описания релиза");
                if let Some(p) = filepicker(h) {
                    launch_update(&p, &self.hash)?
                }
            }
            "latest" => {
                self.page = Main;
                self.launch(id)
            }
            "connected" => {
                if ask("подобрать профиль с сохранением подключения? текущий профиль останется активным до конца поиска. при смене победителя возможен короткий перерыв.") {
                    self.launch(id)
                }
            }
            "scan" => {
                let mut list = profiles(&self.profile.root);
                Pool::load(&list).select(&mut list, id);
                let count = list.len();
                ensure!(count > 0, "нет доступных профилей");
                if ask(&format!("Проверить профили ({count}) и сравнить тройку лучших по 10 сериям? Связь может прерываться.")){self.launch(id)}
            }
            "clear_pool" => {
                if ask("Очистить скрытый пул?\n\nВсе профили вернутся в подбор, счётчики неудач обнулятся. Текущий профиль и история замеров сохранятся.") {
                    self.page=Main;
                    self.launch(id)
                }
            }
            "check" => self.launch(id),
            "lookup" if self.lookup.is_none() => {
                if !cfg!(feature="terminal"){self.status = "Проверяю версию…".into();}
                self.lookup = Some(thread::spawn(latest_app_tag));
            }
            "self" => {
                self.page = Updates;
                self.launch(id)
            }
            x if x.starts_with("dir") => {
                let p = self.dirs.get(x[3..].parse::<usize>()?).context("Выберите папку ещё раз")?.clone();
                self.choose(p)?
            }
            x if x.starts_with("pick") => {
                let name = self.rows.get(x[4..].parse::<usize>()?).context("Выберите профиль ещё раз")?.0.clone();
                if !ask(&format!("Перейти на профиль {} и проверить его? Связь может ненадолго прерваться. При сбое попробую вернуть прежний профиль.",short(&name))) {
                    return Ok(false);
                }
                self.page = Main;
                self.launch(&name)
            }
            _ => {}
        }
        Ok(false)
    }
}
