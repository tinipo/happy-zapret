static PROXY: Mutex<Option<(String, String)>> = Mutex::new(None);
fn test_proxy() {
    if cancelled().is_err() {return}
    let local = telegram().unwrap_or_else(|e| e.to_string());
    if cancelled().is_err() {return}
    let _ = atomic(home().join("telegram-status.txt"), &local);
    let status = tg_release().unwrap_or_else(|_| "нет связи с GitHub".into());
    if cancelled().is_err() {return}
    log(
        home().join("watch.log"),
        &format!("TGWSProxy · {local} · {status}"),
    );
    *PROXY.lock().unwrap() = Some((local, format!("v{} / {status}", filever(&tgpath()))))
}
fn open(url: impl AsRef<std::ffi::OsStr>) {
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
    unsafe {
        let mut b = [0u16; 4096];
        let mut d = OPENFILENAMEW::default();
        let filter = w("Установщик\0*.exe\0");
        d.lStructSize = size_of_val(&d) as _;
        d.hwndOwner = h;
        d.lpstrFilter = filter.as_ptr();
        d.lpstrFile = b.as_mut_ptr();
        d.nMaxFile = 4096;
        d.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
        (GetOpenFileNameW(&mut d) != 0).then(|| P::from(string(&b)))
    }
}
fn folder(h: HWND) -> Option<P> {
    unsafe {
        let mut d = BROWSEINFOW::default();
        d.hwndOwner = h;
        d.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX;
        let title = w("Выберите папку zapret или bin");
        d.lpszTitle = title.as_ptr();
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
    unsafe {
        use windows_sys::Win32::System::{DataExchange::*, Memory::*};
        let mut s = String::new();
        if OpenClipboard(h) != 0 {
            let b = GetClipboardData(13);
            if !b.is_null() {
                let p = GlobalLock(b);
                if !p.is_null() {
                    s = string(std::slice::from_raw_parts(
                        p.cast(),
                        (GlobalSize(b) / 2).min(128),
                    ));
                    GlobalUnlock(b);
                }
            }
            CloseClipboard();
        }
        s.trim().into()
    }
}
impl App {
    fn launch(&mut self, job: &str) {self.launch_with_proxy(job,true)}
    fn launch_with_proxy(&mut self, job:&str, proxy_enabled:bool){
        if self.work.is_some() {
            return;
        }
        self.notice=None;
        self.timer=CheckTimer::Idle;
        self.fresh_measurement = false;
        self.proxy_fresh = !proxy_enabled;
        if !proxy_enabled { self.tg_status="автозапуск выключен".into(); }
        if pause_state() != 0
            && !matches!(
                job,
                "resume" | "self" | "proxyrestart" | "clear_pool" | "install"
            )
        {
            self.status = "Пауза · возобновите zapret в трее".into();
            self.progress = -1;
            self.toast = true;
            self.until = Some(Instant::now() + ms(2000));
            return;
        }
        if job.starts_with("import:") && active(&self.profile.root).is_err() {
            alert("Закройте другой экземпляр zapret перед импортом.");
            return;
        }
        if !self.setup
            && job != "self"
            && job != "latest"
            && job != "clear_pool"
            && job != "proxyrestart"
            && active(&self.profile.root).is_err()
        {
            self.status = "Работает другая копия zapret".into();
            self.progress = -1;
            self.toast = true;
            self.until = Some(Instant::now() + ms(2000));
            return;
        }
        if let Err(e) = cancel::begin() {
            self.progress = -1;
            self.status = format!("{e:#}");
            return;
        }
        if matches!(job,"startup"|"check"|"scan"|"connected") || profile_id(job) {
            self.timer=CheckTimer::Running(Instant::now());
        }
        self.job = job.into();

        self.progress = 1;
        self.status = "Подготовка…".into();
        self.until = None;
        self.toast = !self.setup && job != "self";
        *STATUS.lock().unwrap() = String::new();
        let auto = self.auto;
        let tg = self.tg;
        let src = if same(&P::from(&self.choice), &self.profile.root) && !self.choice.is_empty() {
            "/keep".to_owned()
        } else {
            self.choice.clone()
        };
        let job = job.to_string();
        let root = self.profile.root.clone();
        let expected = self.release.clone();
        self.work = Some(thread::spawn(move || match job.as_str() {
            "install" => wizard(&src, auto, tg),
            "self" => update_app(&expected.context("Проверьте версию")?),
            "proxyrestart" => restart_proxy(),
            "restart" | "resume" => {
                dispatch(&job)?;
                if active(&root)?.is_some() {
                    set_pause(0)?;
                }
                Ok(())
            }
            j if j.starts_with("pause") => {
                let minutes = j[5..].parse()?;
                dispatch("pause")?;
                if active(&root)?.is_none() {
                    set_pause(minutes)?;
                }
                Ok(())
            }
            "clear_pool" => dispatch("clear_pool"),
            _ => {
                let proxy = proxy_enabled.then(||thread::spawn(test_proxy));
                let res = (|| -> Result<()> {
                    if job == "latest" {
                        report(12, "Проверяю релизы Flowseal", "");
                        let (v, _) = latest()?;
                        if newer(&v, &version(&root))
                            && ask(&format!("Установить zapret {v} и проверить соединение?"))
                        {
                            dispatch("update")?
                        } else {
                            report(100, &format!("Версия zapret на GitHub — {v}"), "")
                        }
                        Ok(())
                    } else {
                        dispatch(match job.as_str() {
                            "check" => "current",
                            "startup" => "check",
                            other => other,
                        })
                    }
                })();
                if let Some(proxy)=proxy{let _=proxy.join();}
                res
            }
        }));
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
        [home().join("rust-result.txt"), vault().join("result.txt"), home().join("monitor-result.txt")]
            .into_iter().map(read)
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
                self.data = data;
                self.when = when.into();
                if count > 1 { break; }
            }
        }
    }
    fn recover_after_error(&mut self) {
        if self.setup || matches!(self.job.as_str(), "self" | "proxyrestart" | "clear_pool") {
            return;
        }
        let verified = Profile::load().is_ok_and(|mut p| {
            let running = active(&p.root).ok().flatten();
            let verified = running.is_some()
                && p.detect().is_ok()
                && active(&p.root).ok().flatten() == running;
            self.profile = p;
            self.version = version(&self.profile.root);
            verified
        });
        self.restore_measurement(Self::saved_measurements().filter(|_| verified));
    }
    fn poll(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if self.probing.as_ref().is_some_and(|t| t.is_finished()) {
            self.diag = self.probing.take().unwrap().join().unwrap_or_default();
        }
        if self.lookup.as_ref().is_some_and(|job| job.is_finished()) {
            match self.lookup.take().unwrap().join() {
                Ok(Ok(tag)) => {
                    log(
                        home().join("watch.log"),
                        &format!("Версия happy zapret на GitHub · {tag}"),
                    );
                    self.release = available(&tag);
                    if self.page == Updates && self.work.is_none() {
                        self.status = self
                            .release
                            .as_ref()
                            .map(|v| format!("Доступна {v} · настройки и профиль сохранятся"))
                            .unwrap_or_else(|| "Установлена актуальная версия".into());
                    }
                }
                _ => {
                    self.auto_pending = false;
                    if self.page == Updates && self.work.is_none() {
                        self.status = "Нет связи или доступа к релизам GitHub".into();
                    }
                    log(
                        home().join("watch.log"),
                        "Не удалось проверить версию happy zapret на GitHub",
                    );
                }
            }
        }
        if self.auto_pending && self.lookup.is_none() {
            self.auto_pending = false;
            if self.auto_update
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
            let s = std::mem::take(&mut *STATUS.lock().unwrap());
            if !s.is_empty() && (self.status != "Отменяю проверку" || s.lines().next().is_some_and(|n| matches!(n, "-1" | "98" | "99" | "100"))) {
                self.apply(&s)
            }
            if let Some((s, v)) = PROXY.lock().unwrap().take() {
                self.revision=self.revision.wrapping_add(1);
                self.proxy_fresh = true;
                self.tg_status = s;
                self.tg_version = v
            }
            if self.work.as_ref().unwrap().is_finished() {
                self.timer.stop();
                let result = self
                    .work
                    .take()
                    .unwrap()
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Ошибка фоновой операции")));
                let terminal = std::mem::take(&mut *STATUS.lock().unwrap());
                match self.finished_result(result, &terminal) {
                    Err(e) => {
                        self.progress = -1;
                        self.status = format!("{e:#}");
                        self.recover_after_error();
                        if self.job == "self" {
                            self.release = None;
                        }
                        log(home().join("watch.log"), &self.status)
                    }
                    Ok(()) => {
                        if let Ok(p) = Profile::load() {
                            self.profile = p;
                            self.version = version(&self.profile.root);
                            if self.alt != short(&self.profile.alt) {
                                self.restore_measurement(std::iter::empty());
                            }
                        }
                        if self.job == "proxyrestart" {
                            self.tg_status = read(home().join("telegram-status.txt"));
                        }
                        if self.job == "install" {
                            self.installed = true;
                            self.choice = self.profile.root.display().to_string()
                        }
                    }
                }
                self.until = Some(Instant::now() + ms(2000));
                self.job.clear();
            }
        }
        if self.until.is_some_and(|x| Instant::now() >= x) {
            self.toast = false;
            self.notice=None;
            self.until = None
        }
    }
    fn choose(&mut self, mut p: P) -> Result<()> {
        if p.ends_with("bin") {
            p.pop();
        }
        if !valid(&p) {
            let sub = fs::read_dir(&p)?
                .flatten()
                .map(|x| x.path())
                .filter(|p| valid(p))
                .collect::<Vec<_>>();
            ensure!(sub.len() == 1, "Выберите одну полную сборку zapret");
            p = sub[0].clone()
        }
        safe(&p)?;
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
        if self.work.is_some()
            && !matches!(
                id,
                "later"
                    | "releases"
                    | "open"
                    | "dismiss"
                    | "cancel"
                    | "min"
                    | "glass"
                    | "watch-toggle"
                    | "settings"
                    | "close"
                    | "root"
                    | "log"
                    | "exit"
            )
        {
            return Ok(false);
        }
        match id {
            "width"|"watch-toggle"|"swap-mode"=>{
                let mut next=self.search;
                match id {
                    "width"=>next.cycle(),
                    "watch-toggle"=>next.enabled = !next.enabled,
                    _=>next.auto = !next.auto,
                }
                ensure!(configure_watch(next),"ctrl + alt + L занято или трей недоступен");
                if let Err(e)=next.save(){configure_watch(self.search);return Err(e)}
                self.search=next;
                if next.enabled && active(&self.profile.root).ok().flatten().is_some_and(|pid|!isolate::managed(pid)){self.inform("нужен перезапуск zapret","для изоляции профилей","трей → перезапустить zapret · когда будет удобно",8000);}
                if !next.enabled && matches!(self.job.as_str(),"watch"|"accept") {
                    atomic(home().join("cancel"),"1")?;
                    self.accept_queued = false;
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
            "min" => unsafe {
                ShowWindow(h, SW_MINIMIZE);
            },
            "open" => {
                self.notice=None;
                self.visible = true;
                self.toast = false;
                unsafe {
                    ShowWindow(h, SW_RESTORE);
                    SetForegroundWindow(h);
                }
            }
            "dismiss" => {self.toast=false;self.notice=None},
            "later" => self.release = None,
            "settings" | "sample" | "bg0" | "bg1" | "bg2" | "defaults" | "opacity+"
            | "opacity-" | "blur-" | "blur+" | "motion" | "compact" | "expand" | "art0" | "art1" | "art2"
            | "art3" | "tg_start" | "auto_update" => self.style_action(id)?,
            "glass" => {
                self.glass = (self.glass + 1) % 3;
                atomic(home().join("glass.txt"), self.glass.to_string())?
            }
            "auto" => {
                if !self.setup {
                    autostart(!self.auto)?
                }
                self.auto = !self.auto
            }
            "proxy" => self.tg = !self.tg,
            "install" => {
                if self.installed {
                    Command::new(exe()).current_dir(vault()).spawn()?;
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
                self.accept_queued = false;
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
                    (self.offset + PROFILE_ROWS).min(self.rows.len().saturating_sub(PROFILE_ROWS))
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
                self.selected = Some(x[3..].parse()?);
                self.page = Details
            }
            "updates" => {
                self.page = Updates;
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
            "clear_pool" => self.launch(id),
            "check" => self.launch(id),
            "lookup" if self.lookup.is_none() => {
                self.status = "Проверяю версию…".into();
                self.lookup = Some(thread::spawn(latest_app_tag));
            }
            "self" => {
                self.page = Updates;
                self.launch(id)
            }
            x if x.starts_with("dir") => {
                let p = self.dirs[x[3..].parse::<usize>()?].clone();
                self.choose(p)?
            }
            x if x.starts_with("pick") => {
                let name = self.rows[x[4..].parse::<usize>()?].0.clone();
                self.page = Main;
                self.launch(&name)
            }
            _ => {}
        }
        Ok(false)
    }
}
