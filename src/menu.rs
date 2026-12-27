fn tray_request(h: HWND, message: u32, arg: usize) -> Option<usize> {
    let mut reply = 0;
    if h.is_null() || unsafe {
        SendMessageTimeoutW(h, message, arg, 0, SMTO_ABORTIFHUNG | SMTO_BLOCK, 500, &mut reply)
    } == 0 {
        None
    } else {
        Some(reply)
    }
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
impl App {
    unsafe fn menu(&mut self, h: HWND) -> Result<String> {
        let paused = pause_state();
        let busy = self.work.is_some();
        #[cfg(feature = "terminal")]
        let offline = self.terminal.offline;
        #[cfg(not(feature = "terminal"))]
        let offline = false;
        let can_run = !busy && paused == 0 && !offline;
        let mut point = POINT::default();
        GetCursorPos(&mut point);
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
        let sep = || {
            AppendMenuW(root, MF_SEPARATOR, 0, null());
        };
        let snapshot = active(&self.profile.root);
        let running = matches!(snapshot, Ok(Some(_)));
        let proxy = processes(TG).iter().any(|(_, p)| same(p, &tgpath()));
        let _ = self.profile.detect();
        if !busy && short(&self.profile.alt) != self.alt {
            self.alt = short(&self.profile.alt).into();
            self.data = Series::default();
            self.when.clear();
        }
        let alt = short(&self.profile.alt);
        let state = if snapshot.is_err() {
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
        item(
            root,
            0,
            if proxy {
                "TGWSProxy   ·   запущен"
            } else {
                "TGWSProxy   ·   не запущен"
            },
            false,
        );
        sep();
        item(root, 1, "Открыть", true);
        item(root, 2, "Проверить соединение", can_run);
        if busy {
            item(
                root,
                20,
                "Отменить проверку",
                matches!(
                    self.job.as_str(),
                    "connected" | "scan" | "quick" | "check" | "watch" | "accept"
                ) || profile_id(&self.job),
            );
        }
        item(root, 3, "Быстрый подбор · до 3 профилей", can_run);
        item(root, 4, "Полный подбор…", can_run);
        item(root, 14, "Подбор с подключением…", can_run);
        let list = CreatePopupMenu();
        for (i, p) in alts.iter().enumerate() {
            let name = short(p);
            AppendMenuW(
                list,
                if name == alt { MF_CHECKED } else { MF_STRING },
                100 + i,
                w(name).as_ptr(),
            );
        }
        AppendMenuW(
            root,
            MF_POPUP
                | if can_run && !alts.is_empty() {
                    0
                } else {
                    MF_GRAYED
                },
            list as usize,
            w("выбрать профиль").as_ptr(),
        );
        sep();
        item(root, 5, "Перезапустить zapret", can_run);
        item(root, 6, "Перезапустить TGWSProxy", !busy && !offline);
        if paused != 0 {
            item(root, 7, "Возобновить zapret", !busy && !offline)
        } else {
            let durations = CreatePopupMenu();
            for (i, name) in ["5 минут", "15 минут", "30 минут", "До перезагрузки"]
                .iter()
                .enumerate()
            {
                item(durations, 10 + i, name, true);
            }
            AppendMenuW(
                root,
                MF_POPUP | if can_run && running { 0 } else { MF_GRAYED },
                durations as usize,
                w("приостановить zapret").as_ptr(),
            );
        }
        sep();
        let search = CreatePopupMenu();
        let label = if self.search.enabled {
            "отключить мониторинг"
        } else {
            "включить мониторинг"
        };
        item(search, 15, label, !offline);
        item(
            search,
            16,
            if self.search.auto {
                "замена · автоматически"
            } else {
                "замена · вручную"
            },
            !busy && !offline,
        );
        AppendMenuW(search, MF_SEPARATOR, 0, null());
        for (i, n) in [1, 2, 4].into_iter().enumerate() {
            let mark = if n == self.search.width {
                MF_CHECKED
            } else {
                MF_STRING
            };
            AppendMenuW(
                search,
                mark | if busy { MF_GRAYED } else { 0 },
                21 + i,
                w(format!("×{n}")).as_ptr(),
            );
        }
        let watch = if self.watch_paused {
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
        AppendMenuW(
            root,
            MF_POPUP,
            search as usize,
            w(format!(
                "поиск ×{}   ·   мониторинг {watch}",
                self.search.width
            ))
            .as_ptr(),
        );
        item(root, 17, "Результаты профилей", !busy);
        item(root, 18, "Диагностика", !busy);
        item(root, 19, "Обновления", !busy);
        item(root, 8, "Настройки", true);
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
        if matches!(id, 1 | 8 | 17..=19)
            || (cfg!(feature = "terminal") && matches!(id, 3 | 4 | 14))
        {
            self.visible = true;
            #[cfg(feature = "terminal")]
            {
                self.terminal.zoom = false;
                self.terminal.message = None;
                self.terminal.pending = None;
            }
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
        Ok(match id {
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
            i if i >= 100 && i - 100 < alts.len() => return Ok(short(&alts[i - 100]).to_owned()),
            _ => "",
        }
        .into())
    }
}
