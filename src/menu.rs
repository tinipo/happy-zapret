fn tray_request(h: HWND, message: u32, arg: usize) -> Option<usize> {
    if h.is_null() {
        return None;
    }
    let mut reply = 0;
    // SAFETY: the cross-process message carries only integers. Win32 writes
    // the reply into our local buffer before the synchronous call returns.
    let sent = unsafe {
        SendMessageTimeoutW(h, message, arg, 0, SMTO_ABORTIFHUNG | SMTO_BLOCK, 500, &mut reply)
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
        15 => "watch-toggle",
        16 => "swap-mode",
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
        _ => "",
    }
}
fn tray_opens_window(action: &str, terminal: bool) -> bool {
    matches!(action, "open" | "settings" | "history" | "diag" | "updates")
        || terminal && matches!(
            action,
            "quick" | "scan" | "connected" | "selection" | "offer-apply"
                | "monitor" | "service" | "support-open"
        )
}
#[test]
fn tray_navigation_restores_hidden_window_for_confirmations_and_pages() {
    for (id, name) in [
        (3, "quick"), (4, "scan"), (14, "connected"), (25, "offer-apply"),
        (19, "updates"), (26, "monitor"), (27, "service"), (28, "support-open"), (29, "selection"),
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
impl App {
    /// # Safety
    /// h must be the current thread's live window for the whole popup loop.
    unsafe fn menu(&mut self, h: HWND) -> Result<String> {
        let paused = pause_state();
        let busy = self.work.is_some();
        #[cfg(feature = "terminal")]
        let (terminal, offline) = (self.terminal.enabled, self.terminal.offline);
        #[cfg(not(feature = "terminal"))]
        let (terminal, offline) = (false, false);
        let ready = !busy && !offline && !self.setup;
        let snapshot = active(&self.profile.root);
        let running = matches!(snapshot, Ok(Some(_)));
        let verified = snapshot.is_ok() && (!running || self.profile.detect().is_ok());
        let can_run = ready && verified && paused == 0;
        let managed = snapshot.as_ref().ok().copied().flatten().is_some_and(isolate::managed);
        #[cfg(feature = "terminal")]
        let offer = if terminal && managed && verified && paused == 0 && !offline {
            search::offer_for_ui(&self.profile.root)
        } else {
            None
        };
        #[cfg(not(feature = "terminal"))]
        let offer: Option<search::OfferTicket> = None;
        #[cfg(feature = "terminal")]
        if terminal {
            self.terminal.controls.offer = offer.clone();
            self.terminal.controls.paused = paused != 0;
            self.terminal.controls.managed = managed;
            self.terminal.stopped = verified && !running;
            self.terminal.unknown = !verified;
        }
        let mut point = POINT::default();
        ensure!(GetCursorPos(&mut point) != 0, "Не удалось определить положение курсора");
        let root = CreatePopupMenu();
        ensure!(!root.is_null(), "Меню недоступно");
        let alts = profiles(&self.profile.root);
        let item = |menu: HMENU, cmd: usize, title: &str, enabled: bool| {
            AppendMenuW(
                menu,
                if enabled { MF_STRING } else { MF_GRAYED },
                cmd,
                w(caption(title)).as_ptr(),
            );
        };
        let sep = |menu: HMENU| {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        };
        let submenu = |parent: HMENU, menu: HMENU, title: &str, enabled: bool| {
            AppendMenuW(
                parent,
                MF_POPUP | if enabled { 0 } else { MF_GRAYED },
                menu as usize,
                w(caption(title)).as_ptr(),
            );
        };
        let proxies = processes(TG);
        let proxy = !proxies.is_empty() && {
            let path = tgpath();
            proxies.iter().any(|(_, p)| same(p, &path))
        };
        if !busy && short(&self.profile.alt) != self.alt {
            self.alt = short(&self.profile.alt).into();
            self.data = Series::default();
            self.when.clear();
        }
        let alt = short(&self.profile.alt);
        let state = if !verified {
            "состояние неизвестно"
        } else if paused != 0 {
            "пауза"
        } else if running {
            "работает"
        } else {
            "не запущен"
        };
        item(
            root,
            0,
            &format!("happy zapret   ·   v{VERSION}   /   {alt}   ·   {state}"),
            false,
        );
        sep(root);
        item(root, 1, "Открыть happy zapret", true);
        if paused != 0 {
            item(root, 7, "Возобновить zapret", ready && verified);
        } else if running || !verified {
            item(root, 2, "Проверить текущий профиль", can_run);
        } else if terminal {
            item(root, 24, "Запустить и проверить", can_run);
        } else {
            item(root, 7, "Запустить zapret", can_run);
        }
        if let Some(ticket) = &offer {
            item(
                root,
                25,
                &format!("Применить замену · {}…", ticket.name),
                !self.setup && !self.watch_paused && self.probing.is_none()
                    && !self.action_blocked("offer-apply"),
            );
        }
        if busy {
            item(
                root,
                20,
                "Отменить проверку",
                matches!(
                    self.job.as_str(),
                    "connected" | "scan" | "quick" | "check" | "startup" | "watch" | "accept"
                ) || profile_id(&self.job),
            );
        }
        sep(root);
        let selection = CreatePopupMenu();
        if terminal {
            item(selection, 29, "Открыть подбор профиля", !busy);
            sep(selection);
        }
        item(selection, 3, "Быстрый · до 3 профилей…", can_run);
        item(selection, 4, "Полный подбор…", can_run);
        item(selection, 14, "С сохранением связи до смены…", can_run && managed);
        if running && verified && !managed {
            item(selection, 0, "Для этого режима перезапустите zapret", false);
        }
        sep(selection);
        let list = CreatePopupMenu();
        item(list, 0, "При смене возможен перерыв связи", false);
        sep(list);
        for (command, p) in (100usize..).zip(&alts) {
            let name = short(p);
            AppendMenuW(
                list,
                if running && name == alt { MF_CHECKED | MF_GRAYED } else { MF_STRING },
                command,
                w(name).as_ptr(),
            );
        }
        submenu(selection, list, "Выбрать вручную", can_run && !alts.is_empty());
        item(selection, 17, "Результаты профилей", !busy);
        submenu(root, selection, "Подбор профиля", !busy);
        if paused == 0 {
            let durations = CreatePopupMenu();
            for (command, name) in (10..=13).zip(["5 минут", "15 минут", "30 минут", "До перезагрузки"])
            {
                item(durations, command, name, true);
            }
            submenu(root, durations, "Приостановить zapret", can_run && running);
        }
        let search = CreatePopupMenu();
        if terminal {
            item(search, 26, "Открыть мониторинг", !busy);
            sep(search);
        }
        item(search, 15, if self.search.enabled {
            "Отключить мониторинг"
        } else {
            "Включить мониторинг"
        }, !offline);
        item(
            search,
            16,
            if self.search.auto {
                "Запрашивать подтверждение замены"
            } else {
                "Включить автоматическую замену"
            },
            self.search.enabled && !busy && !offline,
        );
        sep(search);
        item(search, 0, "Параллельные проверки", false);
        for (command, n) in (21..=23).zip([1, 2, 4]) {
            let mark = if n == self.search.width {
                MF_CHECKED
            } else {
                MF_STRING
            };
            AppendMenuW(
                search,
                mark | if ready { 0 } else { MF_GRAYED },
                command,
                w(format!("×{n}")).as_ptr(),
            );
        }
        let watch = if self.search.enabled && (self.watch_paused || paused != 0) {
            "пауза"
        } else if self.search.enabled {
            if self.search.auto {
                "авто"
            } else {
                "вручную"
            }
        } else {
            "выкл"
        };
        submenu(root, search, &format!("Мониторинг · {watch} · ×{}", self.search.width), true);
        sep(root);
        if terminal {
            item(root, 27, "Управление zapret", !busy);
        }
        let tools = CreatePopupMenu();
        item(tools, 5, "Перезапустить zapret", can_run && running);
        item(tools, 6, if proxy {
            "Перезапустить TGWSProxy"
        } else {
            "Запустить TGWSProxy"
        }, ready);
        sep(tools);
        item(tools, 18, "Диагностика соединения", !busy);
        submenu(root, tools, if proxy {
            "Инструменты · TGWSProxy работает"
        } else {
            "Инструменты · TGWSProxy выключен"
        }, !busy);
        item(root, 19, "Обновления", !busy);
        item(root, 8, "Настройки", true);
        if terminal {
            item(root, 28, "Отчёт для поддержки", !offline);
        }
        sep(root);
        item(root, 9, "Выход", !busy && !offline);
        SetForegroundWindow(h);
        let id = TrackPopupMenu(
            root,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            h,
            null(),
        ) as usize;
        DestroyMenu(root);
        PostMessageW(h, WM_NULL, 0, 0);
        let action = tray_action(id);
        if let Some(profile) = id.checked_sub(100).and_then(|i| alts.get(i)) {
            let name = short(profile);
            if !can_run || !ask(&format!(
                "Выбрать профиль {name}? Связь может ненадолго прерваться. При сбое проверки попробую вернуть прежний профиль."
            )) {
                return Ok(String::new());
            }
            #[cfg(feature = "terminal")]
            {
                self.terminal.pending = None;
                self.terminal.message = None;
            }
            return Ok(name.to_owned());
        }
        if action.is_empty() {
            return Ok(String::new());
        }
        #[cfg(feature = "terminal")]
        {
            self.terminal.message = None;
            self.terminal.pending = None;
        }
        if tray_opens_window(action, terminal) {
            self.visible = true;
            self.toast = false;
            #[cfg(feature = "terminal")]
            {
                self.terminal.zoom = false;
            }
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
        // A popup can stay open beyond an offer's expiry. Never accept a
        // different profile from the one the user selected in this menu.
        #[cfg(feature = "terminal")]
        if action == "offer-apply" {
            let latest = search::offer_for_ui(&self.profile.root);
            if latest.is_none() || latest != offer {
                self.terminal.controls.offer = latest;
                return Ok("monitor".to_owned());
            }
        }
        Ok(action.to_owned())
    }
}
