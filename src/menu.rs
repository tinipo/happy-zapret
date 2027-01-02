fn tray_request(h: HWND, message: u32, arg: usize) -> Option<usize> {
    if h.is_null() {
        return None;
    }
    let mut reply = 0;
    // SAFETY: the cross-process message carries only integers. Win32 writes
    // the reply into our local buffer before the synchronous call returns.
    let sent = unsafe {
        SendMessageTimeoutW(
            h,
            message,
            arg,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            500,
            &mut reply,
        )
    };
    (sent != 0).then_some(reply)
}
pub(crate) fn pause_state() -> usize {
    let t = tray();
    if t.is_null() {
        return 0;
    }
    // Never start a switch while the tray cannot confirm its pause state.
    tray_request(t, WM_APP + 3, 0).unwrap_or(99)
}
fn set_pause(minutes: usize) -> Result<()> {
    let t = tray();
    ensure!(
        tray_request(t, WM_APP + 2, minutes) == Some(1),
        "Таймер недоступен. Возобновите zapret через трей."
    );
    Ok(())
}
fn tray_action(id: usize) -> &'static str {
    match id {
        1 => "open",
        2 => "check",
        3 => "quick",
        4 => "scan",
        5 => "restart",
        6 => "proxyrestart",
        7 => "resume",
        8 => "settings",
        9 => "exit",
        10 => "pause5",
        11 => "pause15",
        12 => "pause30",
        13 => "pause99",
        14 => "connected",
        17 => "history",
        18 => "diag",
        19 => "updates",
        20 => "cancel",
        21 => "threads1",
        22 => "threads2",
        23 => "threads4",
        24 => "start-check",
        25 => "offer-apply",
        26 => "monitor",
        27 => "service",
        28 => "support-open",
        29 => "selection",
        30 => "mode-manual",
        31 => "mode-auto",
        32 => "mode-off",
        _ => "",
    }
}
fn tray_opens_window(action: &str, terminal: bool) -> bool {
    matches!(action, "open" | "settings" | "history" | "diag" | "updates")
        || terminal
            && matches!(
                action,
                "quick"
                    | "scan"
                    | "connected"
                    | "selection"
                    | "offer-apply"
                    | "monitor"
                    | "service"
                    | "support-open"
            )
}
#[test]
fn tray_navigation_restores_hidden_window_for_confirmations_and_pages() {
    for (id, name) in [
        (3, "quick"),
        (4, "scan"),
        (14, "connected"),
        (25, "offer-apply"),
        (19, "updates"),
        (26, "monitor"),
        (27, "service"),
        (28, "support-open"),
        (29, "selection"),
    ] {
        assert_eq!(tray_action(id), name);
        assert!(tray_opens_window(name, true));
    }
    for id in [1, 8, 17, 18, 19] {
        assert!(tray_opens_window(tray_action(id), false));
    }
    for id in [0, 2, 5, 6, 7, 9, 20, 24] {
        assert!(!tray_opens_window(tray_action(id), true));
    }
    assert_eq!(tray_action(0), "");
    assert_eq!(tray_action(24), "start-check");
}
#[derive(Debug)]
struct TrayItem {
    title: String,
    id: usize,
    enabled: bool,
    checked: bool,
    children: Vec<TrayItem>,
}
impl TrayItem {
    fn item(id: usize, title: &str, enabled: bool) -> Self {
        Self {
            title: caption(title),
            id,
            enabled,
            checked: false,
            children: vec![],
        }
    }
    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    fn separator() -> Self {
        Self::item(0, "", false)
    }
    fn group(title: &str, items: Vec<Self>) -> Self {
        let enabled = items.iter().any(|i| i.enabled);
        Self {
            children: items,
            ..Self::item(0, title, enabled)
        }
    }
    fn selected(&self, id: usize) -> Option<&str> {
        if !self.enabled || id == 0 {
            return None;
        }
        if self.id == id {
            return Some(&self.title);
        }
        self.children.iter().find_map(|i| i.selected(id))
    }
}

struct TrayMenu {
    items: Vec<TrayItem>,
    #[cfg(feature = "terminal")]
    offer: Option<search::OfferTicket>,
    operation: Instant,
    root: P,
    profile: String,
}
impl TrayMenu {
    fn selected(&self, id: usize) -> Option<&str> {
        self.items.iter().find_map(|item| item.selected(id))
    }

    fn still_valid(&self, id: usize, live: &Self) -> bool {
        let Some(old) = self.selected(id) else {
            return false;
        };
        let profile_sensitive = id >= 100 || matches!(id, 2..=5 | 7 | 10..=14 | 24);
        self.root == live.root
            && live.selected(id) == Some(old)
            && (!profile_sensitive || self.profile == live.profile)
    }
}

#[derive(Default)]
struct TrayState {
    paused: usize,
    running: bool,
    verified: bool,
    managed: bool,
    proxy: bool,
    alt: String,
    profiles: Vec<String>,
    offer: Option<search::OfferTicket>,
}

impl App {
    fn tray_state(&mut self) -> TrayState {
        #[cfg(feature = "motion-preview")]
        if MOTION_PREVIEW {
            let paused = self.preview_paused();
            return TrayState {
                paused,
                running: paused == 0,
                verified: true,
                managed: true,
                proxy: self.preview_proxy(),
                alt: self.alt.clone(),
                profiles: self.rows.iter().map(|(name, _)| name.clone()).collect(),
                offer: None,
            };
        }
        let paused = pause_state();
        let snapshot = active(&self.profile.root);
        let running = matches!(snapshot, Ok(Some(_)));
        let managed = snapshot
            .as_ref()
            .ok()
            .copied()
            .flatten()
            .is_some_and(isolate::managed);
        let mut profile = self.profile.clone();
        let verified = snapshot.is_ok() && (!running || profile.detect().is_ok());
        let proxies = processes(TG);
        let proxy = !proxies.is_empty() && proxies.iter().any(|(_, p)| same(p, &tgpath()));
        #[cfg(feature = "terminal")]
        let offer = if self.terminal.enabled
            && !self.terminal.offline
            && managed
            && verified
            && paused == 0
            && self.search.enabled
            && !self.search.auto
            && !self.watch_paused
        {
            search::offer_for_ui(&profile.root)
        } else {
            None
        };
        #[cfg(not(feature = "terminal"))]
        let offer = None;
        // Refresh status only. Opening a menu must never acknowledge an error,
        // accept a pending action or change the profile in the running service.
        if !self.tray_busy() && running && verified {
            self.profile.alt.clone_from(&profile.alt);
            if self.alt != short(&profile.alt) {
                self.restore_measurement(std::iter::empty());
            }
        }
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            self.terminal.controls.offer = offer.clone();
            self.terminal.controls.paused = paused != 0;
            self.terminal.controls.managed = managed;
            self.terminal.stopped = verified && !running;
            self.terminal.unknown = !verified;
        }
        TrayState {
            paused,
            running,
            verified,
            managed,
            proxy,
            offer,
            alt: short(&profile.alt).into(),
            profiles: profiles(&profile.root),
        }
    }

    fn tray_busy(&self) -> bool {
        #[cfg(feature = "motion-preview")]
        if MOTION_PREVIEW {
            return self.preview_checking();
        }
        self.work.is_some()
    }

    fn tray_can_cancel(&self) -> bool {
        self.tray_busy()
            && (matches!(
                self.job.as_str(),
                "connected" | "scan" | "quick" | "check" | "startup" | "watch" | "accept"
            ) || profile_id(&self.job)
                || MOTION_PREVIEW)
    }

    fn tray_menu(&self, state: TrayState) -> TrayMenu {
        let TrayState {
            paused,
            running,
            verified,
            managed,
            proxy,
            alt,
            profiles,
            offer,
        } = state;
        #[cfg(feature = "terminal")]
        let (terminal, offline, updates) = (
            self.terminal.enabled,
            self.terminal.offline && !MOTION_PREVIEW,
            self.has_component_update(),
        );
        #[cfg(not(feature = "terminal"))]
        let (terminal, offline, updates) = (false, false, self.release.is_some());
        let busy = self.tray_busy();
        let ready = !busy && !offline && !self.setup;
        let can_run = ready && verified && paused == 0;
        let allowed = |id| !self.action_blocked(tray_action(id));
        let item = TrayItem::item;
        let sep = TrayItem::separator;
        let group = TrayItem::group;
        let status = if !verified {
            "состояние неизвестно"
        } else if paused != 0 {
            "пауза"
        } else if running {
            "работает"
        } else {
            "не запущен"
        };
        let brand = if MOTION_PREVIEW {
            "тест 03"
        } else {
            "happy zapret"
        };
        let header = if verified && !alt.is_empty() {
            format!("{brand}  ·  {alt}  ·  {status}")
        } else {
            format!("{brand}  ·  {status}")
        };
        let mut root = vec![
            item(0, &header, false),
            item(1, "открыть happy zapret", true),
            sep(),
        ];
        if let Some(ticket) = &offer {
            root.push(item(
                25,
                &format!("применить замену · {}\tCtrl + Alt + L", ticket.name),
                !self.setup
                    && !self.watch_paused
                    && self.probing.is_none()
                    && self.accept_queued.is_none()
                    && allowed(25),
            ));
        }
        let cancellable = self.tray_can_cancel();
        if paused != 0 {
            root.push(item(7, "возобновить zapret", ready && verified));
        } else if cancellable {
            let label = match self.job.as_str() {
                "scan" | "connected" | "quick" => "отменить подбор",
                "watch" => "отменить фоновую проверку",
                _ => "отменить проверку",
            };
            root.push(item(20, label, true));
        } else if running || !verified {
            root.push(item(2, "проверить связь", can_run));
        } else if terminal {
            root.push(item(24, "запустить и проверить", can_run));
        } else {
            root.push(item(7, "запустить zapret", can_run));
        }

        let mut selection = vec![
            item(14, "с текущей связью…", can_run && running && managed),
            item(3, "быстрый · до 3 профилей…", can_run),
            item(4, "полный подбор…", can_run),
        ];
        if running && verified && !managed {
            selection.insert(1, item(0, "сначала перезапустите zapret", false));
        }
        selection.push(sep());
        if !profiles.is_empty() {
            let mut list = vec![item(0, "возможен перерыв связи", false), sep()];
            for (id, p) in (100usize..).zip(profiles.iter()) {
                let name = short(p);
                let current = running && name == alt;
                list.push(item(id, name, can_run && !current).checked(current));
            }
            selection.push(group("выбрать вручную", list));
        }
        selection.push(item(17, "сравнить профили", allowed(17)));
        selection.push(sep());
        let mut widths = Vec::new();
        for (command, n) in (21..=23).zip([1, 2, 4]) {
            let name = if n == 1 {
                "1 профиль"
            } else if n == 2 {
                "2 профиля"
            } else {
                "4 профиля"
            };
            widths.push(
                item(command, name, ready && n != self.search.width)
                    .checked(n == self.search.width),
            );
        }
        selection.push(group(
            &format!("параллельно · ×{}", self.search.width),
            widths,
        ));
        if terminal {
            selection.push(item(29, "настройки подбора", allowed(29)));
        }
        root.push(group("подбор профиля", selection));

        let current = if !self.search.enabled {
            32
        } else if self.search.auto {
            31
        } else {
            30
        };
        let watch = if self.search.enabled && (self.watch_paused || paused != 0) {
            "пауза"
        } else {
            match current {
                30 => "с подтверждением",
                31 => "авто",
                _ => "выкл",
            }
        };
        let mut monitor = Vec::new();
        for (id, name) in [
            (30, "с подтверждением"),
            (31, "автоматически…"),
            (32, "выключен"),
        ] {
            monitor.push(
                item(
                    id,
                    name,
                    id != current && !offline && !self.setup && allowed(id) && (!busy || id == 32),
                )
                .checked(id == current),
            );
        }
        if terminal {
            monitor.push(sep());
            monitor.push(item(26, "настройки мониторинга", allowed(26)));
        }
        root.push(group(&format!("мониторинг · {watch}"), monitor));
        if paused == 0 && running && verified {
            let durations = (10..=13)
                .zip([
                    "5 минут",
                    "15 минут",
                    "30 минут",
                    if MOTION_PREVIEW {
                        "до закрытия демо"
                    } else {
                        "до перезагрузки"
                    },
                ])
                .map(|(id, name)| item(id, name, can_run))
                .collect();
            root.push(group("приостановить zapret", durations));
        }
        root.push(sep());
        root.push(item(18, "диагностика соединения", allowed(18)));
        let mut tools = vec![];
        if terminal {
            tools.push(item(27, "списки и фильтры zapret", allowed(27)));
            tools.push(sep());
        }
        tools.push(item(5, "перезапустить zapret", can_run && running));
        tools.push(item(
            6,
            if proxy {
                "перезапустить TGWSProxy"
            } else {
                "запустить TGWSProxy"
            },
            ready && self.login.proxy.is_none(),
        ));
        if terminal {
            tools.push(sep());
            tools.push(item(28, "отчёт для поддержки", !offline && allowed(28)));
        }
        root.push(group("сервис", tools));
        root.push(item(
            19,
            if updates {
                "обновления · доступны"
            } else {
                "обновления"
            },
            allowed(19),
        ));
        root.push(item(8, "настройки", allowed(8)));
        root.push(sep());
        root.push(item(
            9,
            if MOTION_PREVIEW {
                "закрыть тестовую версию"
            } else {
                "выход"
            },
            ready,
        ));
        TrayMenu {
            items: root,
            operation: self.operation_started,
            root: self.profile.root.clone(),
            profile: alt,
            #[cfg(feature = "terminal")]
            offer,
        }
    }

    // Snapshot IDs are never interpreted against a different list of profiles.
    // Re-check state after an arbitrarily long interaction with the menu.
    fn tray_choice(&mut self, menu: &TrayMenu, id: usize) -> Option<String> {
        let selected = menu.selected(id)?;
        let action = tray_action(id);
        if id == 20 {
            return (menu.operation == self.operation_started && self.tray_can_cancel())
                .then(|| action.to_owned());
        }
        if self.action_blocked(action) {
            return None;
        }
        #[cfg(feature = "terminal")]
        if action == "offer-apply" {
            let state = self.tray_state();
            if state.offer.is_none()
                || state.offer != menu.offer
                || !menu.still_valid(id, &self.tray_menu(state))
            {
                return Some("monitor".to_owned());
            }
        }
        if id >= 100 || matches!(id, 2..=7 | 9..=14 | 21..=24 | 30..=32) {
            let state = self.tray_state();
            if !menu.still_valid(id, &self.tray_menu(state)) {
                return None;
            }
        }
        if id >= 100 {
            if !profile_id(selected) || (!MOTION_PREVIEW && !ask(&format!(
                "Выбрать профиль {selected}? Связь может ненадолго прерваться. При сбое проверки попробую вернуть прежний профиль."
            ))) {return None}
            return Some(selected.to_owned());
        }
        (!action.is_empty()).then(|| action.to_owned())
    }

    fn finish_tray_menu(&mut self, h: HWND, menu: TrayMenu, id: usize) -> String {
        let Some(action) = self.tray_choice(&menu, id) else {
            return String::new();
        };
        #[cfg(feature = "terminal")]
        let terminal = {
            // Only a valid, explicit choice may dismiss an existing prompt.
            self.terminal.message = None;
            self.terminal.pending = None;
            self.terminal.enabled
        };
        #[cfg(not(feature = "terminal"))]
        let terminal = false;
        if tray_opens_window(&action, terminal) {
            self.visible = true;
            self.toast = false;
            #[cfg(feature = "terminal")]
            {
                self.terminal.zoom = false;
                self.terminal.still = None;
            }
            // SAFETY: this method is called only from the main window loop.
            unsafe {
                ShowWindow(h, SW_RESTORE);
                SetForegroundWindow(h);
            }
        }
        action
    }
}

#[cfg(test)]
#[path = "tray_tests.rs"]
mod tray_tests;
