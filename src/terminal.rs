#[cfg(test)]
include!("terminal_tests.rs");
include!("terminal_interaction.rs");
include!("menu_motion.rs");
include!("toast_motion.rs");
include!("toast_text.rs");
include!("terminal_views.rs");
include!("support_ui.rs");
include!("controls.rs");
include!("update_center.rs");

const PALETTE: [u32; 8] = [
    WHITE, 0x193f1ca, 0x1cefe78, 0x19ed3ff, 0x1c1abff, 0x1ff9bc5, 0x1ff9772, 0x1ffda7c,
];
const ACCENT_FILE: &str = "accent.txt";
// One shared waterline for all services, in logical pixels above the baseline.
const BAR_STEPS: i32 = 28;
const BAR_DURATION_MS: u128 = 400;
fn bar_level(elapsed: Duration) -> i32 {
    (elapsed.as_millis().min(BAR_DURATION_MS) * BAR_STEPS as u128 / BAR_DURATION_MS) as i32
}

// Quantize once, against the same scale for all three services, on every frame.
fn latency_height(value: i32, maximum: i32) -> i32 {
    let m = i64::from(maximum.max(1));
    ((i64::from(value) * i64::from(BAR_STEPS) + m / 2) / m).clamp(1, i64::from(BAR_STEPS)) as i32
}

fn latency_bar(
    c: &Canvas,
    start: i32,
    bottom: i32,
    width: i32,
    height: i32,
    shade: u32,
    step: i32,
) {
    if width < 1 || height < 1 {
        return;
    }
    let top = bottom - height;
    if step >= height {
        c.fill(start, top, width, height, shade);
        return;
    }
    // A dim footprint preserves the final scale without lighting the top early.
    let tone = |percent: u32| {
        if shade <= 255 {
            return shade * percent / 100;
        }
        [0, 8, 16].into_iter().fold(0x1000000, |rgb, bit| {
            rgb | ((((shade >> bit) & 255) * percent / 100) << bit)
        })
    };
    let filled = step.max(0);
    c.fill(start, top, width, height - filled, tone(20));
    if filled > 0 {
        c.fill(start, bottom - filled, width, filled, shade);
    }
}
#[derive(Default)]
struct Terminal {
    controls: Controls,
    report_status: String,
    clear_armed: Option<Instant>,
    enabled: bool,
    offline: bool,
    color: u32,
    zoom: bool,
    still: Option<usize>,
    zap_check: Option<JoinHandle<Result<String>>>,
    tg_check: Option<JoinHandle<Result<String>>>,
    zap_status: String,
    tg_status: String,
    upgrade_zap: bool,
    upgrade_tg: Option<String>,
    pending: Option<Confirmation>,
    stopped: bool,
    unknown: bool,
    effect: Option<Instant>,
    changing: String,
    flight: Option<Flight>,
    meter: SmoothMeter,
    toast_fx: ToastFx,
    message: Option<(String, usize)>,
    app_status: String,
    update_errors: [Option<String>; 3],
}
impl Terminal {
    fn failure(&mut self, index: usize, res: std::thread::Result<Result<String>>) -> String {
        let error = match res {
            Ok(Err(e)) => e,
            _ => anyhow::anyhow!("поток проверки завершился с ошибкой"),
        };
        self.save_failure(index, error)
    }
    fn save_failure(&mut self, index: usize, e: anyhow::Error) -> String {
        let short = if let Some(r) = e.downcast_ref::<reqwest::Error>() {
            if r.is_timeout() {
                "истекло время ожидания".into()
            } else if let Some(code) = r.status() {
                format!("github · http {}", code.as_u16())
            } else if r.is_connect() {
                "ошибка подключения".into()
            } else if r.is_decode() {
                "неверный ответ github".into()
            } else {
                "ошибка запроса".into()
            }
        } else {
            "ошибка проверки".to_string()
        };
        let names = ["happy zapret", "zapret", "tgwsproxy"];
        let Some((component, slot)) = names.get(index).zip(self.update_errors.get_mut(index))
        else {
            return short;
        };
        let details = format!("{component} · {short}\n{e:#}");
        #[cfg(not(test))]
        log(home().join("watch.log"), &details.replace('\n', " · "));
        *slot = Some(details);
        short
    }
    fn poll(&mut self) {
        if let Some(check) = self.zap_check.take_if(|t| t.is_finished()) {
            let res = check.join();
            self.upgrade_zap = false;
            self.zap_status = match res {
                Ok(Ok(v)) if !v.is_empty() => {
                    self.upgrade_zap = true;
                    format!("доступна {v}")
                }
                Ok(Ok(_)) => "актуально".into(),
                failure => self.failure(1, failure),
            }
        }
        if let Some(check) = self.tg_check.take_if(|t| t.is_finished()) {
            self.upgrade_tg = None;
            self.tg_status = match check.join() {
                Ok(Ok(tag)) if !tag.is_empty() => {
                    self.upgrade_tg = Some(tag.clone());
                    format!("доступна {tag}")
                }
                Ok(Ok(_)) => "актуально".into(),
                failure => self.failure(2, failure),
            }
        }
    }
    fn save_color(&mut self, rgb: u32) -> Result<()> {
        atomic(home().join(ACCENT_FILE), format!("{:06x}", rgb & 0xffffff))?;
        self.color = rgb;
        Ok(())
    }
    fn readable(color: u32) -> u32 {
        // Blend dark picks toward white until text remains legible on transparent backgrounds.
        let rgb = [(color >> 16) & 255, (color >> 8) & 255, color & 255];
        let l = (rgb[0] * 213 + rgb[1] * 715 + rgb[2] * 72) / 1000;
        if l >= 160 {
            return color;
        }
        rgb.into_iter()
            .fold(1, |a, n| (a << 8) | (n + (255 - n) * (160 - l) / (255 - l)))
    }
}
fn checked(on: bool, label: &str) -> String {
    format!("[{}] {label}", if on { "x" } else { " " })
}
fn thread_label(active: usize, n: usize) -> String {
    if active == n {
        format!("[×{n}]")
    } else {
        format!(" ×{n} ")
    }
}
fn action_hint(id: &str) -> Option<&'static str> {
    Some(match id {
        "threads1" => "по одному профилю за раз",
        "threads2" => "до двух профилей одновременно",
        "threads4" => "до четырёх профилей одновременно",
        "scan" => "во время подбора возможны перерывы связи",
        "connected" => "текущий профиль работает до смены",
        "check" => "замерить задержку текущего профиля",
        "folders" => "выбрать папку с исходной сборкой zapret",
        "root" => "открыть рабочую копию в проводнике",
        "clear_pool" => "вернуть скрытые профили в подбор",
        "enlarge" => "открыть рисунок и просмотреть кадры",
        _ => return None,
    })
}
fn width_value(id: &str) -> Option<usize> {
    match id {
        "threads1" => Some(1),
        "threads2" => Some(2),
        "threads4" => Some(4),
        _ => None,
    }
}
impl App {
    fn start_terminal(&mut self) {
        self.terminal.enabled = true;
        #[cfg(feature = "motion-preview")]
        if MOTION_PREVIEW {
            self.init_preview();
            return;
        }
        self.load_update_choices(&home());
        if !self.setup {
            self.refresh_running_state();
        }
        let accent = look_path(&home(), ACCENT_FILE, "preview-accent.txt");
        self.terminal.color = u32::from_str_radix(read(accent).trim(), 16)
            .ok()
            .filter(|&n| n <= 0xffffff)
            .unwrap_or(0xffffff)
            | 0x1000000;
        if !self.setup && !look_path(&home(), LOOK_FILE, "preview-look.txt").exists() {
            self.look.art = 0;
            self.art = Some(Art::load());
            self.look.opacity = 65;
            self.look.blur = 65;
        }
    }
    fn refresh_running_state(&mut self) {
        let current = active(&self.profile.root);
        self.terminal.stopped = matches!(current, Ok(None));
        self.terminal.unknown = current.is_err();
        if !cfg!(test) && !self.setup && !self.terminal.offline {
            self.terminal.controls.paused = pause_state() != 0;
            self.terminal.controls.managed = current.ok().flatten().is_some_and(isolate::managed);
            self.terminal.controls.offer = search::offer_for_ui(&self.profile.root);
        }
    }
    fn check_zap_version(&mut self) {
        self.sync_zap_version(version(&self.profile.root));
        self.terminal.update_errors[1]=None;
        self.terminal.zap_status = "проверка…".into();
        self.terminal.upgrade_zap = false;
        let current = self.version.clone();
        self.terminal.zap_check = Some(thread::spawn(move || {
            let (v, _) = latest()?;
            Ok(if newer(&v, &current) {v} else {String::new()})
        }));
    }
    fn terminal_action(&mut self, h: HWND, id: &str) -> Result<bool> {
        if let Some((_, offset)) = &mut self.terminal.message {
            let step = if self.page == Compact { 7 } else { 17 };
            match id {
                "error-next" => *offset += step,
                "error-prev" => *offset = offset.saturating_sub(step),
                "restore-profile" if self.terminal.stopped => {
                    self.terminal.message = None;
                    self.page = self.home_page();
                    self.launch("resume");
                }
                "close" => self.terminal.message = None,
                "min" | "exit" | "open" | "dismiss" => return Ok(false),
                _ => {}
            }
            return Ok(true);
        }
        if matches!(id, "scan" | "connected" | "quick") {
            self.terminal_request(id)?;
            return Ok(true);
        }
        if self.terminal.pending.take().is_some() && id == "close" {
            return Ok(true);
        }
        if self.controls_action(id)? { return Ok(true); }
        if id.starts_with("support-") || self.page == Support && id == "close" {
            self.report_action(id)?;
            return Ok(true);
        }
        if id == "error-more" {
            self.terminal.show_error(self.status.clone());
            return Ok(true);
        }
        if let Some(i) = id
            .strip_prefix("failure-")
            .and_then(|v| v.parse::<usize>().ok())
        {
            if let Some(Some(text)) = self.terminal.update_errors.get(i) {
                self.terminal.show_error(text.clone())
            }
            return Ok(true);
        }
        if let Some(width) = width_value(id) {
            let mut cfg = self.search;
            cfg.width = width;
            if !self.terminal.offline {
                cfg.save()?;
            }
            self.search = cfg;
            self.record_state();
            return Ok(true);
        }
        if let Some(n) = id.strip_prefix("color-") {
            if let Some(&v) = n.parse::<usize>().ok().and_then(|i| PALETTE.get(i)) {
                self.terminal.save_color(v)?;
            }
            return Ok(true);
        }
        match id {
            "disarm" => {}
            "folder-up" => self.offset = self.offset.saturating_sub(8),
            "folder-down" => self.offset = (self.offset + 8).min(self.dirs.len().saturating_sub(8)),
            "custom-color" => {
                let mut swatches = [0u32; 16];
                let mut choose = CHOOSECOLORW::default();
                choose.lStructSize = size_of_val(&choose) as u32;
                choose.hwndOwner = h;
                choose.rgbResult = (self.terminal.color & 0xffffff).swap_bytes() >> 8;
                choose.lpCustColors = swatches.as_mut_ptr();
                choose.Flags = CC_RGBINIT | CC_FULLOPEN;
                // SAFETY: ChooseColorW is synchronous. The sized structure and its
                // writable buffer of 16 COLORREFs outlive the modal dialog.
                if unsafe { ChooseColorW(&mut choose) } != 0 {
                    self.terminal
                        .save_color((choose.rgbResult.swap_bytes() >> 8) | 0x1000000)?;
                }
            }
            "small" => {
                self.style_action("compact")?;
                self.page = self.home_page();
            }
            "enlarge" => {
                self.terminal.zoom = true;
                self.terminal.still = (!self.look.animate_art).then_some(0);
            }
            "art-back" | "close" if self.terminal.zoom => {
                self.terminal.zoom = false;
                self.terminal.still = None;
            }
            "freeze" => {
                self.terminal.still = if self.terminal.still.is_some() {
                    None
                } else {
                    Some(self.art_index())
                };
            }
            "frame-" | "frame+" => {
                let n = self.frame_count();
                self.terminal.still =
                    Some((self.art_index() + if id == "frame+" { 1 } else { n - 1 }) % n);
            }
            "art0" | "art1" | "art2" | "art3" => {
                self.terminal.still = (self.terminal.zoom && !self.look.animate_art).then_some(0);
                self.style_action(id)?;
            }
            "defaults" => {
                self.terminal.save_color(WHITE)?;
                self.style_action(id)?;
            }
            "zap-releases" => open("https://github.com/Flowseal/zapret-discord-youtube/releases"),
            "lookup" | "check-zap" | "check-tg" | "check-all" => {
                self.check_components(self.requested_updates(id))?;
            }
            "update-tg" => {
                if self.terminal.upgrade_tg.is_some() && self.login.proxy.is_none() {
                    self.launch("update-tg");
                }
            }
            "latest" => {
                self.sync_zap_version(version(&self.profile.root));
                if self.terminal.upgrade_zap && self.terminal.zap_check.is_none() {
                    self.launch("latest");
                } else {
                    self.check_components([false, true, false])?;
                }
            }
            "updates" => {
                if !self.terminal.offline && !cfg!(test) && self.work.is_none() {
                    self.sync_zap_version(version(&self.profile.root));
                }
                return Ok(false);
            }
            _ if id == "rating" || id.starts_with("bar") || id.starts_with("metric-open") => {
                self.act(h, "details")?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    fn frame_count(&self) -> usize {
        match self.look.art {
            0 => 8,
            1 => 96,
            _ => 1,
        }
    }
    fn art_index(&self) -> usize {
        if let Some(i) = self.terminal.still {
            return i % self.frame_count();
        }
        if self.terminal.zoom && !self.look.animate_art {
            return (self.art_time * if self.look.art == 1 { 12. } else { 10. }) as usize
                % self.frame_count();
        }
        if !self.look.animate_art {
            return 0;
        }
        if self.look.art == 1 {
            (self.art_time * 12.) as usize % 96
        } else {
            self.frame
        }
    }
    fn slot(&self, page: Page) -> (i32, i32, i32, i32) {
        if self.terminal.zoom && matches!(page, Main | Settings) {
            return (128, 114, 656, 420);
        }
        match page {
            Main | Setup => (522, 69, 352, 162),
            Settings => (532, 76, 340, 168),
            Compact => (292, 54, 118, 86),
            Toast => (300, 46, 132, 105),
            _ => unreachable!(),
        }
    }
    fn paint_slot(&self, c: &Canvas, page: Page) {
        let area = self.slot(page);
        let (x, y, w, h) = area;
        let f = self.art_index();
        if self.look.art == 1 {
            c.sky(area, f)
        } else if let Some(art) = &self.art {
            let width = (6 * (h - 2) / 5).min(w - 2);
            c.girl(
                art,
                x + (w - width) / 2,
                y + (h - width * 5 / 6) / 2,
                f,
                width,
            );
        }
    }
    fn terminal_animation(&self, c: &Canvas, page: Page) -> Option<(i32, i32, i32, i32)> {
        if page == Toast && c.expanded_toast {
            return None;
        }
        if (!self.look.animate_art && !self.terminal.zoom)
            || self.look.art >= 2
            || self.terminal.still.is_some()
        {
            return None;
        }
        let (x, y, w, h) = self.slot(page);
        c.fill(x, y, w, h, 0);
        self.paint_slot(c, page);
        Some((x, y, w, h))
    }
    fn graphic(&self, c: &mut Canvas, page: Page) {
        if self.look.art == 3 {
            return;
        }
        self.paint_slot(c, page);
        if page != Toast && page != Compact && !self.terminal.zoom {
            let (x, y, w, h) = self.slot(page);
            c.target(x, y, w, h, "enlarge");
        }
    }
    fn frame_counter(&self, c: &mut Canvas) {
        c.fill(36, 565, 160, 24, 0);
        c.t(
            36,
            565,
            160,
            14,
            &format!("{:02} / {:02}", self.art_index() + 1, self.frame_count()),
        );
    }
    fn show_frames(&self, c: &mut Canvas) {
        c.link(30, 10, 90, 38, "← назад", "art-back");
        c.text((140, 17, 320, 16), "кадры", 255, true, true, 0);
        c.rule(34, 60, 844);
        self.art_options(c, 300, 67, false);
        self.paint_slot(c, self.page);
        c.rule(34, 544, 844);
        self.frame_counter(c);
        if self.frame_count() > 1 {
            c.button((365, 558, 42, 34), "←", "frame-", 0);
            c.button(
                (414, 558, 84, 34),
                if self.terminal.still.is_some() {
                    "пуск"
                } else {
                    "пауза"
                },
                "freeze",
                0,
            );
            c.button((505, 558, 42, 34), "→", "frame+", 0);
        }
        c.primary(770, 558, 108, 34, "готово", "art-back")
    }
    fn terminal_page(&self, c: &mut Canvas, page: Page) -> bool {
        c.accent = Terminal::readable(self.terminal.color);
        if let Some((ref msg, offset)) = self.terminal.message {
            if page != Toast {
                self.terminal_error(c, page, msg, offset);
                return true;
            }
        }
        if self.terminal.zoom && matches!(page, Main | Settings) {
            self.show_frames(c);
            return true;
        }
        match page {
            Main => self.terminal_main(c),
            Compact => self.terminal_mini(c),
            Settings => self.terminal_settings(c),
            Support => self.report_page(c),
            Service | Monitor | Selection => self.controls_page(c, page),
            Updates => self.terminal_updates(c),
            Setup => self.terminal_setup(c),
            Folders => self.terminal_folders(c),
            Toast => self.terminal_toast(c),
            _ => return false,
        }
        true
    }
    fn brand(&self, c: &mut Canvas, page: Page) {
        let mini = page == Compact;
        let (left, h) = if mini { (18, 48) } else { (34, 60) };
        c.icon(left, (h - 26) / 2, 26);
        c.text(
            (left + if mini { 29 } else { 34 }, (h - 23) / 2, if mini { 100 } else { 126 }, if mini { 14 } else { 17 }),
            NAME,
            255,
            true,
            true,
            0,
        );
        let w = page.size().0;
        if !mini {
            c.text(
                (190, 20, 84, 14),
                if MOTION_PREVIEW { "тест · 03" } else { concat!("v", env!("CARGO_PKG_VERSION")) },
                191,
                true,
                false,
                0,
            );
            Self::draw_clock(c, &clock());
        }
        c.window_button(w - 106, (h - 38) / 2, 38, "min");
        c.window_button(
            w - 62,
            (h - 38) / 2,
            38,
            if page.returns_back() { "back" } else { "close" },
        );
        c.rule(left, h, w - 2 * left)
    }
    fn threads(&self, c: &mut Canvas, x: i32, y: i32) {
        for (i, (n, id)) in [(1, "threads1"), (2, "threads2"), (4, "threads4")]
            .into_iter()
            .enumerate()
        {
            let left = x + 44 * i as i32;
            let selected = self.search.width == n;
            let color = if self.work.is_some() {
                137
            } else if c.hot == id {
                c.hover()
            } else if selected {
                c.accent
            } else {
                217
            };
            c.text(
                (left, y + 8, 44, 15),
                &if selected && self.look.motion && self.terminal.pulse().is_some() {
                    self.option_label(true, &format!("×{n}"), id)
                } else {
                    thread_label(self.search.width, n)
                },
                color,
                true,
                selected,
                1,
            );
            if self.work.is_none() {
                c.target(left, y, 44, 38, id)
            }
        }
    }
    fn terminal_title(&self, c: &mut Canvas, mini: bool, stats: &ProfileStats<'_>) {
        let (x, y, w, sz) = if mini {
            (18, 54, 158, 35)
        } else {
            (34, 90, 314, 66)
        };
        let name = if self.alt.is_empty() {
            "–"
        } else {
            self.alt.as_str()
        };
        let size = sz.min(w * 16 / (name.chars().count().max(1) as i32 * 9));
        let color = if c.hot == "history" { c.hover() } else { 255 };
        c.text(
            (x, y, w, if mini { 13 } else { 14 }),
            if self.terminal.controls.paused {
                "на паузе"
            } else if self.work.is_none() && self.terminal.stopped {
                "остановлен"
            } else if self.work.is_none() && self.terminal.unknown {
                "статус неизвестен"
            } else if self.progress_visible() || mini {
                "профиль"
            } else {
                "активный профиль"
            },
            198,
            false,
            false,
            0,
        );
        c.profile_name(
            x,
            y + if mini { 19 } else { 24 } + (sz - size) / 2,
            w,
            size,
            name,
            color,
        );
        c.text(
            (x, y + if mini { 64 } else { 100 }, w, if mini { 13 } else { 14 }),
            match stats.grade() {
                _ if self.work.is_none() && (self.terminal.stopped || self.terminal.unknown || self.terminal.controls.paused) => "последний замер",
                "Cloudflare · высокий джиттер" if mini => "высокий джиттер",
                "Cloudflare · высокая задержка" if mini => "высокая задержка",
                label => label,
            },
            color,
            true,
            false,
            0,
        );
        if !mini {
            c.text(
                (238, 90, 75, 14),
                "сменить",
                if c.hot == "history" { c.hover() } else { 200 },
                true,
                false,
                2,
            );
        }
        c.target(x, y, w, if mini { 86 } else { 122 }, "history");
        let (qx, qw) = if mini { (188, 92) } else { (363, 143) };
        let q = stats.quality();
        let qink = if c.hot == "rating" {
            c.hover()
        } else {
            c.accent
        };
        c.text(
            (qx, y, qw, if mini { 13 } else { 14 }),
            "качество",
            198,
            false,
            false,
            0,
        );
        c.text(
            (qx, y + if mini { 22 } else { 39 }, qw, if mini { 25 } else { 40 }),
            &val(q),
            qink,
            true,
            false,
            0,
        );
        let score_end = c.numeric_width(if mini { 25 } else { 40 }, &val(q));
        c.text(
            (qx + (score_end + 5).max(if mini { 45 } else { 68 }), y + if mini { 32 } else { 58 }, 46, 13),
            "/ 100",
            207,
            true,
            false,
            0,
        );
        let (_, line, _, _) = Self::quality_bar(c, mini, q, self.reveal_step());
        c.target(qx, y, qw, line - y + 9, "rating");
    }
    fn quality_bar(c: &Canvas, mini: bool, score: i32, step: i32) -> Strip {
        let (x, y, w) = if mini { (188, 124, 92) } else { (363, 197, 143) };
        c.fill(x, y, w, 3, 56);
        let width = w * score.clamp(0, 100) * step.clamp(0, BAR_STEPS) / (100 * BAR_STEPS);
        if width > 0 {
            c.fill(x, y, width, 3, c.accent);
        }
        (x, y, w, 3)
    }
    fn metric_rect(i: usize, mini: bool) -> (i32, i32, i32, i32, i32) {
        if mini {
            (18 + 131 * i as i32, 131, 156, 55, 9)
        } else {
            (34 + 281 * i as i32, 281, 258, 104, 20)
        }
    }
    fn metrics(&self, c: &mut Canvas, mini: bool, stats: &ProfileStats<'_>) {
        for (i, ((name, values), lane)) in SERVICES
            .into_iter()
            .zip(&self.data)
            .zip(&stats.lanes)
            .enumerate()
        {
            let (left, w, y, h, pad) = Self::metric_rect(i, mini);
            if i > 0 {
                c.fill(left, y, 1, h, 65)
            }
            let metric = format!("metric-open{i}");
            let hot = c.hot == metric || c.hot.starts_with(&format!("bar{i}:"));
            if hot {
                c.fill(left + 1, y, w - 2, h, 20)
            }
            // Neighbouring hit boxes share their edge, including the divider.
            c.target(left, y, w, h, &metric);
            let x = left + pad;
            let span = w - 2 * pad;
            c.text(
                (x, y, span, if mini { 13 } else { 15 }),
                name,
                251,
                true,
                true,
                0,
            );
            let median = val(lane.median);
            let sz = if mini { 23 } else { 38 };
            let top = y + if mini { 21 } else { 25 };
            c.text((x, top, span, sz), &median, 255, true, false, 0);
            let dx = c.numeric_width(sz, &median) + 5;
            if span - dx > 22 {
                c.text(
                    (x + dx, top + sz - 14, span - dx, 13),
                    "мс",
                    201,
                    true,
                    false,
                    0,
                );
            }
            if mini {
                continue;
            }
            let good = lane.good;
            c.text(
                (x + span - 85, y, 85, 13),
                &format!("{good}/{}", values.len()),
                202,
                true,
                false,
                2,
            );
        }
        if !mini {
            self.terminal_bars(c, true, self.reveal_step());
        }
    }
    fn terminal_bars(&self, c: &mut Canvas, register: bool, step: i32) {
        let max = self.data[..3]
            .iter()
            .flatten()
            .copied()
            .max()
            .unwrap_or(1)
            .max(1);
        for (i, values) in self.data[..3].iter().enumerate() {
            let (left, w, y, _, pad) = Self::metric_rect(i, false);
            let (x, span) = (left + pad, w - 2 * pad);
            let count = values.len() as i32;
            // Split each 3px gutter at its midpoint. The end samples own the
            // padding up to the next service so a horizontal sweep stays on data.
            let boundary = |j| match j {
                0 => left,
                n if n == count => left + w,
                _ => x + (span + 3) * j / count - 2,
            };
            for (j, &v) in values.iter().enumerate() {
                let j = j as i32;
                let start = x + (span + 3) * j / count;
                let end = x + (span + 3) * (j + 1) / count - 3;
                let id = format!("bar{i}:{j}");
                let shade = if c.hot == id {
                    255
                } else if c.accent == WHITE {
                    198
                } else {
                    c.accent
                };
                if v >= 0 {
                    latency_bar(
                        c,
                        start,
                        y + 100,
                        end - start,
                        latency_height(v, max),
                        shade,
                        step,
                    );
                } else {
                    for p in (start..end - 1).step_by(4) {
                        c.fill(p, y + 95, 2, 5, 158)
                    }
                }
                if register {
                    let from = boundary(j);
                    c.target(from, y + 71, boundary(j + 1) - from, 31, &id);
                }
            }
        }
    }
    fn terminal_timer(c: &mut Canvas, right: i32, y: i32, s: u64) {
        let time = if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        } else {
            format!("{:02}:{:02}", s / 60, s % 60)
        };
        c.fill(right - 82, y, 82, 24, 0);
        c.text((right - 82, y, 82, 14), &time, c.accent, true, true, 2);
    }
    fn status_line(&self, c: &mut Canvas, mini: bool, stats: &ProfileStats<'_>) {
        let running = self.progress_visible();
        if let Some(p) = &self.terminal.pending {
            c.text((34, 396, 726, 14), &p.warning(), c.accent, true, false, 0);
            c.link(758, 387, 120, 38, "[ отмена ]", "disarm");
            return;
        }
        let text = if self.job=="watch" {
            "проверяю связь в фоне".to_owned()
        } else if self.job=="accept" {
            "перепроверка перед заменой".to_owned()
        } else if self.job=="service-ui" {
            self.status.clone()
        } else if running {
            format!("{} · {}%", self.status, self.display_percent())
        } else if let Some(bar) = c.hot.strip_prefix("bar") {
            bar.split_once(':')
                .and_then(|(i, j)| {
                    let i = i.parse::<usize>().ok()?;
                    let v = *self.data.get(i)?.get(j.parse::<usize>().ok()?)?;
                    Some(format!(
                        "{} · {}",
                        SERVICES.get(i)?,
                        if v < 0 {
                            "ошибка".into()
                        } else {
                            format!("{v} мс")
                        }
                    ))
                })
                .unwrap_or_default()
        } else if let Some((i, name, lane)) = c
            .hot
            .strip_prefix("metric-open")
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| Some((i, SERVICES.get(i)?, stats.lanes.get(i)?)))
        {
            format!(
                "{} · {} {}",
                name,
                if i == 2 {
                    "джиттер"
                } else {
                    "разброс"
                },
                unit(lane.variation(i == 2))
            )
        } else if let Some(hint) = action_hint(&c.hot) {
            hint.to_owned()
        } else if c.hot == "tg" {
            format!("{} · {}", self.tg_version, self.tg_status)
        } else if self.progress < 0
            || self.data[0].is_empty()
            || self.status != format!("{} · {}", self.alt, stats.grade())
                && !self.fresh_measurement
        {
            self.status.clone()
        } else {
            let n = self.data[0].len();
            format!(
                "{}{n} {} · {}",
                if mini { "" } else { "медиана https · " },
                match n {
                    1 => "серия",
                    2..=4 => "серии",
                    _ => "серий",
                },
                self.when
            )
        };
        let (x, y, w) = if mini {
            (18, 225, 394)
        } else {
            (34, 396, if running { 844 } else { 452 })
        };
        let timer = self.timer.seconds();
        let tw = if timer.is_some() { 82 } else { 0 };
        if let Some(s) = timer {
            Self::terminal_timer(c, x + w, y, s);
        }
        if self.work.is_none()
            && self.progress < 0
            && !matches!(
                self.status.as_str(),
                "Подбор отменён" | "Подбор отменён · предыдущий профиль восстановлен"
            )
        {
            let label = if mini && self.status.contains("ошибка восстановления") {
                "[ ! ] сбой возврата"
            } else if self.status.contains("ошибка восстановления") {
                "[ ! ] ошибка восстановления"
            } else {
                "[ ! ] сообщение"
            };
            c.text((x, y, w - tw - 120, 14), label, 238, true, false, 0);
            c.link(
                x + w - tw - 120,
                y - 8,
                120,
                36,
                "[ подробнее ]",
                "error-more",
            );
        } else {
            c.text((x, y, w - tw, 14), &text, 210, true, false, 0);
        }
        self.paint_meter(c, if mini {Compact} else {Main});
    }
    fn terminal_main(&self, c: &mut Canvas) {
        let stats = ProfileStats::new(&self.data);
        let busy = self.progress_visible();
        let available = |id| if busy { "" } else { id };
        self.brand(c, Main);
        c.link(404, 10, 106, 38, "компактно", available("small"));
        c.link(510, 10, 115, 38, if self.has_component_update() { "обновления *" } else { "обновления" }, available("updates"));
        c.link(625, 10, 76, 38, "сервис", "service");
        c.link(701, 10, 96, 38, "настройки", "settings");
        self.terminal_title(c, false, &stats);
        self.graphic(c, Main);
        c.rule(34, 240, 844);
        self.metrics(c, false, &stats);
        c.rule(34, 380, 844);
        self.status_line(c, false, &stats);
        if !busy && self.terminal.pending.is_none() {
            c.link(502, 387, 108, 38, "[ замеры ]", "details");
            c.link(610, 387, 120, 38, "[ профили ]", "history");
            c.link(730, 387, 148, 38, "[ диагностика ]", "diag");
        }
        self.main_actions(c);
    }
    fn terminal_mini(&self, c: &mut Canvas) {
        let stats = ProfileStats::new(&self.data);
        self.brand(c, Compact);
        c.link(148, 5, 94, 38, "развернуть", "expand");
        c.link(242, 5, 82, 38, "настройки", "settings");
        self.terminal_title(c, true, &stats);
        self.graphic(c, Compact);
        c.rule(18, 147, 394);
        self.metrics(c, true, &stats);
        c.rule(18, 217, 394);
        self.status_line(c, true, &stats);
        let (label,id)=self.primary_task();
        c.button((18,264,191,40),if id=="start-check" {"запуск и тест"} else {label},id,0);
        let (title, id) = if self.terminal.controls.offer.is_some() && !self.watch_paused
            && !self.terminal.controls.paused && self.search.enabled && !self.search.auto {
            ("принять замену","offer-apply")
        } else if self.has_component_update() {
            ("обновления", "updates")
        } else {
            ("мониторинг", "monitor")
        };
        c.primary(221,264,191,40,title,if self.action_blocked(id){""}else{id});
    }
    fn art_options(&self, c: &mut Canvas, x: i32, y: i32, hide: bool) {
        let choices = [(1, "звёзды"), (0, "always"), (2, "trollind"), (3, "скрыть")];
        for (index, (n, label)) in choices.into_iter().enumerate() {
            if n == 3 && !hide {
                continue;
            }
            let t = self.option_label(self.look.art == n, label, &format!("art{n}"));
            c.link(x + 92 * index as i32, y, 92, 36, &t, &format!("art{n}"))
        }
    }
    fn background_options(&self, c: &mut Canvas) {
        for (i, (kind, label, action)) in Background::options().into_iter().enumerate() {
            let t = self.option_label(self.look.background == kind, label, action);
            c.link(138 + 116 * i as i32, 78, 116, 36, &t, action);
        }
    }
    fn settings_toggles(&self, c: &mut Canvas, only: Option<&str>) -> Option<(i32, i32, i32, i32)> {
        let mut area = None;
        for (i, (label, id)) in [
            (checked(self.look.motion, "эффекты интерфейса"), "motion"),
            (checked(self.look.compact, "компактное окно"), "compact"),
            (checked(self.auto, "запуск при входе в windows"), "auto"),
            (
                checked(self.tg_start, "tgwsproxy при входе в windows"),
                "tg_start",
            ),
            (
                checked(self.search.enabled, "мониторинг · 15 с"),
                "watch-toggle",
            ),
            (
                "как менять профиль →".to_string(),
                "monitor",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if only.is_some_and(|selected| selected != id) {
                continue;
            }
            let x = 34 + 428 * (i % 2) as i32;
            let y = 343 + 49 * (i / 2) as i32;
            area = Some((x, y, 416, 38));
            c.button((x, y, 416, 38), &label, if self.action_blocked(id) { "" } else { id }, 0);
            self.switch_sparks(c, id, (x, y, 416, 38));
        }
        area
    }
    fn art_toggle(&self, c: &mut Canvas) -> Strip {
        let area = (532, 263, 139, 36);
        c.button(area, &checked(self.look.animate_art, "анимация"), "art-motion", 0);
        self.switch_sparks(c, "art-motion", area);
        area
    }
    fn patch_option(&self, c: &mut Canvas, page: Page) -> Option<(i32, i32, i32, i32)> {
        let id = self.terminal.changing.as_str();
        let hits = c.hits.len();
        let area = if self.terminal.zoom && matches!(page, Main | Settings) {
            if !id.starts_with("art") {
                return None;
            }
            c.fill(300, 67, 276, 36, 0);
            self.art_options(c, 300, 67, false);
            Some((300, 67, 276, 36))
        } else if matches!(page, Selection | Settings) && id.starts_with("threads") {
            let (x, y) = if page == Selection { (267, 442) } else { (116, 497) };
            c.fill(x, y, 132, 38, 0);
            self.threads(c, x, y);
            Some((x, y, 132, 38))
        } else if page == Settings && id.starts_with("bg") {
            c.fill(138, 78, 368, 36, 0);
            self.background_options(c);
            Some((138, 78, 368, 36))
        } else if page == Updates {
            UPDATE_SWITCHES.iter().position(|v| *v == id).map(|i| self.update_sparks(c,i))
        } else if page == Settings && id == "art-motion" {
            Some(self.art_toggle(c))
        } else if page == Settings && id.starts_with("color-") {
            Some(self.palette_sparks(c))
        } else if page == Settings && id.starts_with("art") {
            c.fill(138, 127, 368, 36, 0);
            self.art_options(c, 138, 127, true);
            Some((138, 127, 368, 36))
        } else if page == Settings {
            self.settings_toggles(c, Some(id))
        } else {
            None
        };
        // Same controls, same hit zones. Keep the original z-order.
        c.hits.truncate(hits);
        area
    }
    fn terminal_settings(&self, c: &mut Canvas) {
        self.brand(c, Settings);
        c.text((408, 18, 320, 16), "настройки", 238, true, true, 0);
        c.t(34, 86, 94, 14, "фон");
        self.background_options(c);
        c.t(34, 135, 94, 14, "графика");
        self.art_options(c, 138, 127, true);
        c.t(34, 184, 94, 14, "акцент");
        for (i, &v) in PALETTE.iter().enumerate() {
            let x = 151 + 33 * i as i32;
            let id = format!("color-{i}");
            if v == self.terminal.color || c.hot == id {
                c.fill(
                    x - 4,
                    180,
                    28,
                    28,
                    if v == self.terminal.color { 245 } else { 145 },
                );
                c.fill(x - 3, 181, 26, 26, 0);
            }
            c.fill(x, 184, 20, 20, v);
            c.target(x - 5, 178, 30, 32, &id);
        }
        c.link(
            425,
            177,
            88,
            34,
            &format!("#{:06x}", self.terminal.color & 0xffffff),
            "custom-color",
        );
        self.graphic(c, Settings);
        if self.look.motion && self.terminal.pulse().is_some() && self.terminal.changing.starts_with("color-") {
            self.palette_sparks(c);
        }
        for (y, l, v, max, on, minus, plus, id) in [
            (
                224,
                "прозрачность",
                100 - self.look.opacity as usize,
                95,
                self.transparency_enabled(),
                "opacity+",
                "opacity-",
                "trans",
            ),
            (
                264,
                "размытие",
                self.look.blur,
                100,
                self.look.background == Background::Blur && self.can_blur,
                "blur-",
                "blur+",
                "strength",
            ),
        ] {
            c.t(34, y + 7, 120, 14, l);
            c.fill(163, y + 16, 143, 2, 65);
            if on {
                let end = (142 * v / max) as i32;
                c.fill(163, y + 16, end.max(1), 2, c.accent);
                c.fill(161 + end, y + 9, 5, 16, c.accent);
                c.target(159, y, 151, 35, id)
            }
            c.button((326, y, 34, 34), "−", if on && v > 0 { minus } else { "" }, 0);
            let value = if on { format!("{v}%") } else { "–".into() };
            c.text((360, y + 7, 66, 14), &value, 235, true, false, 1);
            c.button(
                (426, y, 34, 34),
                "+",
                if on && v < max { plus } else { "" },
                0,
            );
        }
        self.art_toggle(c);
        c.button((681, 263, 197, 36), "пример уведомления", if self.action_blocked("sample") { "" } else { "sample" }, 0);
        c.rule(34, 322, 844);
        self.settings_toggles(c, None);
        c.t(34, 506, 75, 14, "поиск");
        self.threads(c, 116, 497);
        c.label(260, 506, 198, 13, "профилей одновременно");
        let report_label = if support::failed() {
            "отчёт о работе · ошибка записи →"
        } else if self.report_recording() {
            "отчёт о работе · вкл →"
        } else {
            "отчёт о работе · выкл →"
        };
        c.button((462, 490, 416, 38), report_label, "support-open", 0);
        c.rule(34, 545, 844);
        c.link(25, 558, 147, 38, "сбросить вид", "defaults");
        let note = if self.work.is_some() {
            "Часть настроек доступна после проверки"
        } else if self.look.background == Background::Blur && !self.can_blur && self.look.blur != 0 {
            "Размытие недоступно · включён чёрный фон"
        } else if self.look.background == Background::Blur && self.look.opacity == 100 {
            "Увеличьте прозрачность, чтобы увидеть фон"
        } else if self.look.background == Background::Blur && self.look.opacity < 55 {
            "На светлом фоне уменьшите прозрачность для читаемости"
        } else {
            "Tab · выбор     Enter · применить     Esc · назад"
        };
        c.text((185, 568, 545, 13), note, 184, true, false, 1);
        c.primary(752, 558, 126, 37, "готово", "close");
    }
    fn terminal_toast(&self, c: &mut Canvas) {
        // A click intended for a game must not restore the main window.
        if self.notice.is_none() || self.login.notice {
            c.target(0, 0, 448, 224, "open");
        }
        c.icon(17, 7, 23);
        c.t(48, 9, 180, 15, NAME);
        c.window_button(397, 2, 34, "dismiss");
        c.rule(18, 39, 412);
        let frame = self.terminal.toast_fx.frame;
        if self.look.motion {
            if let Some(sweep) = frame.sweep {
                sweep.draw(c, false);
            }
            if frame.plus > 0 {
                c.text((276, 9, 28, 14), "[+]", spark_ink(c.accent, frame.plus), true, true, 1);
            }
        }
        self.graphic(c, Toast);
        if let Some([title, line, hint]) = &self.notice {
            self.toast_notice(c, title, line, hint);
        } else {
            self.toast_metrics(c);
            if let Some(s) = self.timer.seconds() {
                let t = if s >= 3600 {
                    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                } else {
                    format!("{:02}:{:02}", s / 60, s % 60)
                };
                c.text((185, 9, 92, 15), &t, c.accent, true, true, 1);
            }
        }
    }
}
