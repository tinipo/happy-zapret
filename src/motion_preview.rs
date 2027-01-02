//! Standalone UI sample. Never controls the installed tray or network.
use super::*;

#[derive(Default)]
pub(super) struct PreviewState {
    pub(super) recording: bool,
    pub(super) session: bool,
    playback: Option<Playback>,
    pause: Option<(usize, Instant)>,
    proxy: bool,
}

impl PreviewState {
    fn paused_at(&self, now: Instant) -> usize {
        match self.pause {
            Some((99, _)) => 99,
            Some((minutes, start))
                if now.saturating_duration_since(start)
                    < Duration::from_secs(minutes as u64 * 60) =>
            {
                minutes
            }
            _ => 0,
        }
    }
}

// Timings are absolute offsets from the click. A slow or suspended message
// loop skips overdue steps instead of replaying a backlog of notifications.
const RESULT: u64 = 3_000;
const RESULT_END: u64 = 5_400;
const OFFER: u64 = 5_850;
const OFFER_END: u64 = 8_850;
const SWITCH: u64 = 9_300;
const FINISH: u64 = 12_300;

struct Playback {
    start: Instant,
    check_only: bool,
    shown: Option<Stage>,
    saved: Option<Metrics>,
}

// Only these fields are shared with the regular measurements toast. The
// example never switches a profile, touches history or starts a worker.
struct Metrics {
    status: String,
    data: Series,
    progress: i32,
    fresh: bool,
    timer: CheckTimer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Checking(i32, usize),
    Completed,
    Gap,
    Offer,
    Switched,
}

fn stage_at(elapsed: u128) -> Option<Stage> {
    use Stage::*;
    Some(match u64::try_from(elapsed).ok()? {
        0..300 => Checking(0, 0),
        300..540 => Checking(6, 0),
        540..840 => Checking(14, 1),
        840..1_180 => Checking(25, 1),
        1_180..1_375 => Checking(39, 2),
        1_375..1_750 => Checking(43, 2),
        1_750..2_180 => Checking(57, 3),
        2_180..2_470 => Checking(72, 4),
        2_470..2_800 => Checking(81, 4),
        2_800..RESULT => Checking(94, 5),
        RESULT..RESULT_END => Completed,
        RESULT_END..OFFER | OFFER_END..SWITCH => Gap,
        OFFER..OFFER_END => Offer,
        SWITCH..FINISH => Switched,
        _ => return None,
    })
}

fn demo_measurements(count: usize) -> Series {
    let mut samples = parse("ALT12|5|170,147,193,201,158|124,137,123,128,134|72,157,86,151,82");
    for lane in &mut samples {
        lane.truncate(count);
    }
    samples
}

#[test]
fn sample_uses_the_real_jitter_grade_and_two_silent_intervals() -> Result<()> {
    let data = demo_measurements(5);
    assert_eq!(grade(&data), "Cloudflare · высокий джиттер");
    let mut previous = 0;
    for t in 0..RESULT {
        let Some(Stage::Checking(progress, count)) = stage_at(t.into()) else {
            bail!("нет шага проверки на {t} мс");
        };
        assert!((previous..100).contains(&progress) && count <= 5);
        previous = progress;
    }
    assert!(matches!(stage_at(3_000), Some(Stage::Completed)));
    assert!(matches!(stage_at(5_400), Some(Stage::Gap)));
    assert!(matches!(stage_at(5_850), Some(Stage::Offer)));
    assert!(matches!(stage_at(8_850), Some(Stage::Gap)));
    assert!(matches!(stage_at(9_300), Some(Stage::Switched)));
    assert!(stage_at(12_300).is_none());
    assert!(stage_at(u128::MAX).is_none());
    Ok(())
}

#[test]
fn tray_preview_stays_local_and_expires_without_a_worker() -> Result<()> {
    let mut a = App::new(false);
    a.terminal.enabled = true;
    a.init_preview();
    assert!(!a.preview_proxy());
    for (id, minutes) in [
        ("pause5", 5),
        ("pause15", 15),
        ("pause30", 30),
        ("pause99", 99),
    ] {
        assert_eq!(a.preview_action(id)?, Some(false));
        assert_eq!(a.preview_paused(), minutes);
        assert!(a.terminal.controls.paused);
        a.tick_preview(Instant::now() + Duration::from_secs(minutes as u64 * 60));
        assert_eq!(a.terminal.controls.paused, minutes == 99);
    }
    a.preview_action("ALT5")?;
    assert_eq!(a.alt, "ALT12");
    for id in [
        "resume",
        "restart",
        "proxyrestart",
        "proxyrestart",
        "threads4",
        "mode-manual",
    ] {
        assert_eq!(a.preview_action(id)?, Some(false));
    }
    assert_eq!(a.preview_paused(), 0);
    assert!(a.preview_proxy() && a.search.enabled && !a.search.auto);
    assert_eq!(a.search.width, 4);
    a.preview_action("general (ALT5)")?;
    assert_eq!(a.alt, "ALT5");
    assert_eq!(short(&a.profile.alt), a.alt);
    assert_eq!(a.data, a.rows[1].1);
    a.preview_action("ALT999")?;
    assert_eq!(a.alt, "ALT5");
    for id in [
        "diag",
        "settings",
        "updates",
        "service",
        "selection",
        "monitor",
    ] {
        assert!(offline_action(id));
        assert_eq!(a.preview_action(id)?, None);
    }
    for id in ["history", "support-open", "sample", "cancel"] {
        assert_eq!(a.preview_action(id)?, Some(false));
    }
    assert!(!a.preview_playing() && a.work.is_none() && a.probing.is_none());
    a.terminal.show_error("демо".into());
    assert_eq!(a.preview_action("exit")?, Some(true));
    Ok(())
}

struct Scratch(P);
impl Drop for Scratch {
    fn drop(&mut self) {
        // Only the appearance and accent controls persist in this private
        // directory. Never recurse into an unexpected entry.
        for file in [LOOK_FILE, ACCENT_FILE] {
            let _ = fs::remove_file(self.0.join(file));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

pub(crate) fn run_preview() -> Result<()> {
    let temp = env::temp_dir();
    safe(&temp)?;
    let dir = temp.join(format!("happy-ascii-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&dir)?;
    let folder = Scratch(dir);
    LAB_STATE
        .set(folder.0.clone())
        .map_err(|_| anyhow::anyhow!("Повторный запуск демо"))?;
    super::run("")
}

impl App {
    pub(super) fn preview_paused(&self) -> usize {
        self.preview.paused_at(Instant::now())
    }

    pub(super) fn preview_proxy(&self) -> bool {
        self.preview.proxy
    }

    // Reuse the UI clock. No system resume command, timer or worker is needed.
    fn sync_preview_pause(&mut self, now: Instant) {
        let paused = self.preview.paused_at(now) != 0;
        if !paused {
            self.preview.pause = None;
        }
        if self.terminal.controls.paused != paused {
            self.terminal.controls.paused = paused;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn preview_profile(&mut self, id: &str) {
        let name = short(id);
        let Some((_, data)) = self.rows.iter().find(|(raw, _)| short(raw) == name) else {
            return;
        };
        if self.preview_paused() != 0 || self.alt == name {
            return;
        }
        let data = data.clone();
        self.stop_preview();
        self.alt = name.to_owned();
        self.profile.alt = if name == "GENERAL" {
            "general".into()
        } else {
            format!("general ({name})")
        };
        self.data = data;
        self.fresh_measurement = !self.data[0].is_empty();
        self.progress = if self.fresh_measurement { 100 } else { 0 };
        self.timer = CheckTimer::Idle;
        self.when = if self.fresh_measurement {
            clock()
        } else {
            String::new()
        };
        self.status = format!("{name} · {}", grade(&self.data));
        self.reveal = Instant::now();
        self.report_id = self.report_id.wrapping_add(1);
        self.inform(
            "профиль выбран",
            name,
            "демо · соединение не менялось",
            2500,
        );
    }

    pub(super) fn preview_playing(&self) -> bool {
        self.preview.playback.is_some()
    }

    pub(super) fn preview_checking(&self) -> bool {
        self.preview
            .playback
            .as_ref()
            .is_some_and(|p| matches!(p.shown, Some(Stage::Checking(..))))
    }

    pub(super) fn start_preview(&mut self, now: Instant, check_only: bool) {
        self.stop_preview();
        self.operation_started = now;
        let saved = Metrics {
            status: std::mem::take(&mut self.status),
            data: std::mem::take(&mut self.data),
            progress: self.progress,
            fresh: self.fresh_measurement,
            timer: std::mem::replace(&mut self.timer, CheckTimer::Running(now)),
        };
        self.preview.playback = Some(Playback {
            start: now,
            check_only,
            shown: None,
            saved: Some(saved),
        });
        self.appeared = now;
        self.terminal.toast_fx = ToastFx::default();
        self.terminal.meter = SmoothMeter::default();
        self.tick_preview(now);
    }

    fn restore_preview_metrics(&mut self) {
        if let Some(saved) = self.preview.playback.as_mut().and_then(|p| p.saved.take()) {
            self.status = saved.status;
            self.data = saved.data;
            self.reveal = Instant::now();
            self.progress = saved.progress;
            self.fresh_measurement = saved.fresh;
            self.timer = saved.timer;
            self.report_id = self.report_id.wrapping_add(1);
        }
    }

    fn stop_preview(&mut self) {
        if self.preview_playing() {
            self.restore_preview_metrics();
            self.preview.playback = None;
            self.notice = None;
            self.until = None;
            self.toast = false;
        }
    }

    pub(super) fn tick_preview(&mut self, now: Instant) {
        self.sync_preview_pause(now);
        let Some(playback) = self.preview.playback.as_mut() else {
            return;
        };
        let start = playback.start;
        let elapsed = now.saturating_duration_since(start).as_millis();
        if playback.check_only && elapsed >= u128::from(RESULT_END) {
            self.stop_preview();
            return;
        }
        let Some(stage) = stage_at(elapsed) else {
            self.stop_preview();
            return;
        };
        if playback.shown == Some(stage) {
            return;
        }
        playback.shown = Some(stage);
        if !matches!(stage, Stage::Checking(..) | Stage::Completed) {
            self.restore_preview_metrics();
        }
        let candidate = if self.alt == "ALT5" { "ALT12" } else { "ALT5" };
        match stage {
            Stage::Checking(progress, count) => {
                self.notice = None;
                self.toast = true;
                self.until = start.checked_add(ms(RESULT_END));
                self.progress = progress;
                self.fresh_measurement = count != 0;
                if self.data[0].len() != count {
                    self.reveal = now;
                    self.data = demo_measurements(count);
                }
                self.status = if count == 0 {
                    "Начинаю проверку…".into()
                } else {
                    format!("Проверка · {count} из 5")
                };
            }
            Stage::Completed => {
                self.status = if self.preview.playback.as_ref().is_some_and(|p| p.check_only) {
                    "Проверка завершена"
                } else {
                    "Подбор завершён"
                }
                .into();
                self.fresh_measurement = true;
                self.progress = 100;
                self.data = demo_measurements(5);
                self.timer = CheckTimer::Done(RESULT / 1_000);
            }
            Stage::Gap => {
                self.toast = false;
                self.until = None;
                self.notice = None;
            }
            Stage::Offer => {
                self.inform(
                    "проблемы с сетью",
                    &format!("найден лучший профиль\n{candidate}"),
                    "ctrl + alt + L · пример без переключения",
                    OFFER_END - OFFER,
                );
                self.until = start.checked_add(ms(OFFER_END));
            }
            Stage::Switched => {
                self.switched_notice(&self.alt.clone(), candidate);
                self.until = start.checked_add(ms(FINISH));
            }
        }
        self.report_id = self.report_id.wrapping_add(1);
    }

    pub(super) fn init_preview(&mut self) {
        self.terminal.offline = true;
        self.terminal.color = PALETTE[1];
        self.terminal.controls.managed = true;
        let service = &mut self.terminal.controls.service;
        service.game = "disabled".into();
        service.ws = "ws-disorder".into();
        service.ip = "по списку · 33336".into();
        service.state = "demo".into();
        self.search = search::Settings {
            width: 2,
            enabled: false,
            auto: false,
        };
        self.look = Look::default();
        self.art = None;
        self.auto = true;
        self.tg_start = true;
        self.auto_update = false;
        self.tg_status = "пример · выключен".into();
        self.alt = "ALT12".into();
        self.profile.alt = "general (ALT12)".into();
        // Keep the five samples in docs/ui-main.png across all screens.
        self.data =
            parse("ALT12|5|100,240,128,175,195|128,98,214,106,144|98,60,112,96,60|180|138|165");
        self.status = format!("{} · {}", self.alt, grade(&self.data));
        self.when = clock();
        self.history_stamp = format!("пример сравнения  /  {}", self.when);
        self.rows = vec![
            (self.alt.clone(), self.data.clone()),
            (
                "ALT5".into(),
                parse(
                    "ALT5|5|245,230,218,276,345|108,125,158,115,153|89,102,118,92,111|230|115|176",
                ),
            ),
            (
                "EXP".into(),
                parse(
                    "EXP|5|360,313,327,326,337|236,155,213,185,173|111,101,132,110,97|206|127|180",
                ),
            ),
            ("SIMPLE FAKE ALT".into(), Series::default()),
            ("ALT8".into(), parse("ALT8|2|-1,-1|-1,-1|98,97")),
        ];
        self.progress = 100;
        self.fresh_measurement = true;
        self.timer = CheckTimer::Done(14);
        self.diag.transfer = "пример · 175 мс".into();
        self.diag.tls = diagnostics::HOSTS
            .map(|_| {
                [
                    "200 · 85 / 140 мс".to_owned(),
                    "200 · 74 / 128 мс".to_owned(),
                ]
            })
            .into();
        self.diag.ping = ["52 мс", "53 мс", "48 мс", "51 мс"]
            .map(String::from)
            .into();
    }

    fn demo_report(&mut self, id: &str) {
        let armed = self
            .terminal
            .clear_armed
            .take()
            .is_some_and(|t| t.elapsed() < ms(8000));
        let state = &mut self.preview;
        self.terminal.report_status = match id {
            "support-open" => {
                if self.page != Support {
                    self.terminal.controls.back_report = Some(self.page);
                }
                self.page = Support;
                "демо · реальные события не записываются"
            }
            "support-toggle" => {
                state.recording = !state.recording;
                state.session &= state.recording;
                "демо · запись показана только на экране"
            }
            "support-cs2" if state.recording => {
                state.session = !state.session;
                "демо · игра не запускается, журналы не читаются"
            }
            "support-cs2" => "включите запись в демо, чтобы посмотреть кнопку сбора данных",
            "support-clear" if !armed => {
                self.terminal.clear_armed = Some(Instant::now());
                ""
            }
            "support-clear" => {
                state.recording = false;
                state.session = false;
                "демо · пример отчёта очищен"
            }
            "support-view" => {
                self.terminal.show_error("Пример отчёта\n\nALT12 · 5 серий\nYouTube · 175 мс\nDiscord · 128 мс\nCloudflare · 96 мс\n\nРеальные данные не собираются.".into());
                ""
            }
            _ => "демо · файлы не сохраняются",
        }.into();
    }

    // Some handles an action here. None delegates only to the existing
    // offline allowlist for navigation, window controls and graphics.
    pub(super) fn preview_action(&mut self, id: &str) -> Result<Option<bool>> {
        // Never forward tray commands to the installed helper, even if a
        // modal dialog was opened between menu creation and activation.
        self.sync_preview_pause(Instant::now());
        if matches!(id, "exit" | "cancel" | "preview-cancel") {
            self.stop_preview();
            return Ok(Some(id == "exit"));
        }
        // Keep the existing open/dismiss behavior after cancelling all future
        // frames. New simulated checks must not inherit the temporary data.
        if matches!(
            id,
            "dismiss" | "open" | "check" | "start-check" | "scan" | "quick" | "connected"
        ) {
            self.stop_preview();
        }
        if self.terminal.message.is_some() {
            return Ok((!offline_action(id)).then_some(false));
        }
        if !matches!(id, "close" | "scan" | "connected" | "quick") {
            self.terminal.pending = None;
        }
        match id {
            "sample" => self.start_preview(Instant::now(), false),
            "pause5" | "pause15" | "pause30" | "pause99" => {
                self.stop_preview();
                let minutes = id[5..].parse()?;
                let now = Instant::now();
                self.preview.pause = Some((minutes, now));
                self.sync_preview_pause(now);
                let label = if minutes == 99 {
                    "до закрытия демо".to_owned()
                } else {
                    format!("на {minutes} мин")
                };
                self.inform("пауза", &label, "демо · соединение не менялось", 2500);
            }
            "resume" | "restart" => {
                self.stop_preview();
                self.preview.pause = None;
                self.sync_preview_pause(Instant::now());
                self.terminal.stopped = false;
                self.terminal.unknown = false;
                self.terminal.controls.managed = true;
                let title = if id == "resume" { "работа возобновлена" } else { "перезапуск zapret" };
                self.inform(title, &self.alt.clone(), "демо · соединение не менялось", 2500);
            }
            "proxyrestart" => {
                self.stop_preview();
                let label = if self.preview.proxy { "перезапущен" } else { "запущен" };
                self.preview.proxy = true;
                self.tg_status = "пример · порт 1443".into();
                self.inform("TGWSProxy", label, "демо · соединение не менялось", 2500);
            }
            _ if profile_id(short(id)) => self.preview_profile(id),
            "close" if matches!(self.page, Main | Compact)
                && !self.terminal.zoom && self.terminal.pending.is_none() => return Ok(Some(true)),
            "auto" => self.auto = !self.auto,
            "tg_start" => self.tg_start = !self.tg_start,
            "auto_update" => self.auto_update = !self.auto_update,
            "zap-notify" => self.terminal.controls.notify_zap = !self.terminal.controls.notify_zap,
            "tg-notify" => self.terminal.controls.notify_tg = !self.terminal.controls.notify_tg,
            "watch-toggle" => self.search.enabled = !self.search.enabled,
            "swap-mode" => self.search.auto = !self.search.auto,
            "threads1" | "threads2" | "threads4" => self.search.width = id[7..].parse()?,
            "mode-off" | "mode-auto" | "mode-manual" => {
                self.search.enabled = id != "mode-off";
                self.search.auto = id == "mode-auto";
            }
            "defaults" => {
                self.look = Look::default();
                self.art = None;
                self.terminal.color = WHITE;
                self.frame = 0;
            }
            "history" => {
                self.page = Table;
                self.selected = None;
                self.offset = 0;
            }
            "folders" => {
                self.terminal.controls.trail.push(self.page);
                self.page = Folders;
                self.offset = 0;
            }
            "check" | "start-check" => self.start_preview(Instant::now(), true),
            "scan" | "quick" | "connected" => {
                self.page = Main;
                self.terminal.controls.trail.clear();
                if self.terminal.pending.take().is_some_and(|p| p.matches(id)) {
                    self.reveal = Instant::now();
                    self.when = clock();
                } else {
                    self.terminal.pending = Some(Confirmation {
                        action: id.into(),
                        armed: Instant::now(),
                        count: self.rows.len(),
                    });
                }
            }
            "check-all" | "check-zap" | "check-tg" | "lookup" => {
                let [app, zap, tg] = self.requested_updates(id);
                if app { self.terminal.app_status = "демо · актуально".into(); }
                if zap { self.terminal.zap_status = "демо · актуально".into(); }
                if tg { self.terminal.tg_status = "демо · актуально".into(); }
            }
            "diagnose" => self.diag.transfer = "демо · 162 мс".into(),
            "log" => self.terminal.show_error("Пример журнала\n\nALT12 · проверка связи\n5 серий · 14 с\n\nВ демо используется пример данных.".into()),
            _ if id.starts_with("support-") => self.demo_report(id),
            _ if id.starts_with("svc-") => {
                let controls = &mut self.terminal.controls;
                let cfg = &mut controls.service;
                match id {
                    "svc-ip-none" => cfg.ip = "выключен".into(),
                    "svc-ip-list" => cfg.ip = "по списку · 33336".into(),
                    "svc-ip-any" => cfg.ip = "все адреса".into(),
                    _ => {
                        if let Some(game) = id.strip_prefix("svc-game-") { cfg.game = game.into(); }
                        if let Some(ws) = id.strip_prefix("svc-yt-") { cfg.ws = ws.into(); }
                    }
                }
                controls.hint = "демо · системные файлы не меняются".into();
            }
            _ if offline_action(id) => return Ok(None),
            _ => self.terminal.show_error("ASCII test\n\nЭто пример интерфейса. Интернет, установка программ и внешние файлы отключены. Все изменения действуют до закрытия окна.".into()),
        }
        Ok(Some(false))
    }
}
