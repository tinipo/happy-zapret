use super::*;
use draw::*;
use std::thread::JoinHandle;
use windows_sys::Win32::UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::*};
#[path = "keyboard.rs"]
mod keyboard;
#[cfg(feature = "motion-preview")]
#[path = "motion_preview.rs"]
mod motion_preview;
#[cfg(feature = "motion-preview")]
pub(super) use motion_preview::run_preview;
#[path = "toast_surface.rs"]
mod toast_surface;
use keyboard::{Keyboard, Target};
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Settings,
    #[cfg(feature = "terminal")]
    Support,
    #[cfg(feature = "terminal")]
    Service,
    #[cfg(feature = "terminal")]
    Monitor,
    #[cfg(feature = "terminal")]
    Selection,
    Compact,
    Main,
    Setup,
    Updates,
    Table,
    Details,
    Diag,
    Folders,
    Toast,
}
use Page::*;
impl Page {
    fn canvas<'a>(
        self,
        h: HWND,
        page: &mut Page,
        cache: &'a mut Option<Canvas>,
    ) -> Result<&'a mut Canvas> {
        let (w, hgt) = self.size();
        if cache.is_none() {
            let c = Canvas::for_window(h, w, hgt)?;
            // SAFETY: this is the current UI thread's main window.
            if unsafe { IsWindowVisible(h) } != 0 {
                c.resize_at_current_position(h)
            } else {
                c.place(h, false)
            }
            *cache = Some(c);
        } else if page.size() != self.size() {
            let c = Canvas::for_window(h, w, hgt)?;
            c.resize_at_current_position(h);
            *cache = Some(c);
        }
        let c = cache.as_mut().context("Не удалось подготовить окно")?;
        if *page != self {
            c.hot.clear();
            *page = self;
        }
        Ok(c)
    }
    fn returns_back(self) -> bool {
        #[cfg(feature = "terminal")]
        if matches!(self, Support | Service | Monitor | Selection) {
            return true;
        }
        matches!(self, Settings | Updates | Folders | Table | Details | Diag)
    }
    fn size(self) -> (i32, i32) {
        match self {
            #[cfg(feature = "terminal")]
            Support | Service | Monitor | Selection => (912, 608),
            Compact => (430, 322),
            Toast => (448, 224),
            Main | Settings | Setup | Updates | Folders | Details | Diag | Table => (912, 608),
        }
    }
}

const PROFILE_ROWS: usize = 12;
const SERVICES: [&str; 3] = ["YouTube", "Discord", "Cloudflare"];
fn val(n: i32) -> String {
    if n < 0 {
        "—".into()
    } else {
        n.to_string()
    }
}
fn unit(n: i32) -> String {
    if n < 0 {
        "—".into()
    } else {
        format!("{n} мс")
    }
}
fn prog(c: &Canvas, x: i32, y: i32, width: i32, n: i32) {
    c.fill(x, y, width, 3, 44);
    c.fill(
        x,
        y,
        if n < 0 {
            width
        } else {
            width * n.min(100) / 100
        },
        3,
        248,
    )
}
struct App {
    #[cfg(feature = "motion-preview")]
    preview: motion_preview::PreviewState,
    #[cfg(feature = "terminal")]
    terminal: Terminal,
    look: Look,
    appeared: Instant,
    reveal: Instant,
    setup: bool,
    page: Page,
    profile: Profile,
    art: Option<Art>,
    art_time: f64,
    search: search::Settings,
    notice: Option<[String; 3]>,
    accept_queued: Option<search::OfferTicket>,
    notice_offer: Option<search::OfferTicket>,
    watch_paused: bool,
    watch_failed: bool,
    operation_started: Instant,
    auto_update: bool,
    auto_pending: bool,
    login: LoginState,
    can_blur: bool,
    visible: bool,
    toast: bool,
    until: Option<Instant>,
    auto: bool,
    tg: bool,
    tg_start: bool,
    installed: bool,
    setup_version: Option<String>,
    setup_proxy: bool,
    choice: String,
    dirs: Vec<P>,
    selected: Option<usize>,
    diag: diagnostics::Diagnostics,
    probing: Option<JoinHandle<diagnostics::Diagnostics>>,
    tails: bool,
    history_stamp: String,
    not_started: Vec<String>,
    pool: Pool,
    rows: Vec<(String, Series)>,
    offset: usize,
    fresh_measurement: bool,
    proxy_fresh: bool,
    progress: i32,
    timer: CheckTimer,
    status: String,
    data: Series,
    alt: String,
    when: String,
    tg_status: String,
    tg_version: String,
    hash: String,
    job: String,
    work: Option<JoinHandle<Result<()>>>,
    revision: u64,
    report_id: u64,
    tick: usize,
    frame: usize,
    release: Option<String>,
    lookup: Option<JoinHandle<Result<String>>>,
    version: String,
}

enum CheckTimer {
    Idle,
    Running(Instant),
    Done(u64),
}
impl CheckTimer {
    fn seconds(&self) -> Option<u64> {
        match self {
            Self::Idle => None,
            Self::Running(start) => Some(start.elapsed().as_secs()),
            Self::Done(s) => Some(*s),
        }
    }
    fn stop(&mut self) {
        if let Some(s) = self.seconds() {
            *self = Self::Done(s);
        }
    }
    fn draw(&self, c: &mut Canvas) {
        if let Some(s) = self.seconds() {
            let time = if s >= 3600 {
                format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
            } else {
                format!("{:02}:{:02}", s / 60, s % 60)
            };
            c.text((737, 456, 89, 15), &time, 218, true, false, 2);
        }
    }
}

fn saved_time(path: &Path) -> Option<String> {
    use windows_sys::Win32::System::Time::*;
    let ticks = fs::metadata(path).ok()?.last_write_time();
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut t = SYSTEMTIME::default();
    // SAFETY: All inputs and outputs are local structures. A null zone selects
    // the current time zone, and UTC is only read after successful conversion.
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut t) == 0
        {
            return None;
        }
    }
    Some(format!(
        "{:02}.{:02} {:02}:{:02}:{:02}",
        t.wDay, t.wMonth, t.wHour, t.wMinute, t.wSecond
    ))
}
impl App {
    fn profile_title(&self, c: &mut Canvas, x: i32, y: i32, width: i32, size: i32) {
        let fit = |title: &str, limit: i32| {
            // Divide before narrowing the untrusted length from a saved report.
            let available = (width.max(0) as usize * 16) / title.len().max(1) / 9;
            available.clamp(1, limit.max(1) as usize) as i32
        };
        let lines = self
            .alt
            .split_once(" ALT")
            .filter(|(base, _)| !base.is_empty() && self.alt.len() > 12);
        if let Some((base, n)) = lines {
            let font = fit(base, size / 2);
            c.t(x, y, width, font, base);
            c.t(x, y + size / 2, width, font, &format!("ALT{n}"));
        } else {
            let font = fit(&self.alt, size);
            c.text(
                (x, y + (size - font) / 2, width, font),
                &self.alt,
                255,
                true,
                true,
                0,
            );
        }
    }

    fn new(setup: bool) -> Self {
        let profile = if MOTION_PREVIEW {
            Profile {
                root: home(),
                ..Default::default()
            }
        } else {
            Profile::load().unwrap_or_default()
        };
        let alt = short(&profile.alt).to_string();
        let version = if MOTION_PREVIEW {
            "2.0.0".into()
        } else {
            version(&profile.root)
        };
        let dirs = if setup && !MOTION_PREVIEW {
            discover()
        } else {
            vec![]
        };
        let choice = dirs
            .first()
            .map(|x| x.display().to_string())
            .unwrap_or_default();
        let fallback = if MOTION_PREVIEW {
            Background::Blur
        } else {
            Background::system()
        };
        let look = if setup {
            Look {
                background: fallback,
                ..Look::default()
            }
        } else {
            Look::load(&home(), fallback)
        };
        let art = match look.art {
            0 => Some(Art::load()),
            2 => Some(Art::mask()),
            _ => None,
        };
        // Snapshot display metadata only. The installer still verifies binaries
        // immediately before use, even if they changed while this page was open.
        let proxy_path = (!MOTION_PREVIEW).then(tgpath);
        let mut a = Self {
            #[cfg(feature = "motion-preview")]
            preview: Default::default(),
            search: search::Settings::load(),
            notice: None,
            accept_queued: None,
            notice_offer: None,
            watch_paused: false,
            watch_failed: false,
            operation_started: Instant::now(),
            auto_update: read(home().join("auto-update.txt")).trim() == "1",
            auto_pending: false,
            login: LoginState::default(),
            art_time: 0.,
            #[cfg(feature = "terminal")]
            terminal: Terminal::default(),
            look,
            appeared: Instant::now(),
            reveal: Instant::now(),
            setup,
            page: if setup {
                Setup
            } else if look.compact {
                Compact
            } else {
                Main
            },
            profile,
            art,
            can_blur: true,
            visible: true,
            toast: false,
            until: None,
            auto: MOTION_PREVIEW || startup().is_ok_and(|p| p.exists()) || setup && !exe().exists(),
            tg: true,
            tg_start: read(home().join("tg-start.txt")).trim() != "0",
            installed: false,
            setup_version: (setup && exe().is_file()).then(|| filever(&exe())),
            setup_proxy: proxy_path.as_ref().is_some_and(|p| p.is_file()),
            choice,
            dirs,
            history_stamp: String::new(),
            not_started: Vec::new(),
            pool: Pool::default(),
            rows: vec![],
            selected: None,
            diag: Default::default(),
            probing: None,
            tails: false,
            offset: 0,
            fresh_measurement: false,
            proxy_fresh: false,
            progress: 0,
            timer: CheckTimer::Idle,
            status: if setup {
                "Активный профиль продолжит работать."
            } else {
                "Готов к проверке"
            }
            .into(),
            data: Series::default(),
            alt,
            when: String::new(),
            tg_status: read(home().join("telegram-status.txt")),
            tg_version: proxy_path
                .map_or_else(|| "v1.12.0".into(), |path| format!("v{}", filever(&path))),
            hash: String::new(),
            job: String::new(),
            work: None,
            revision: 0,
            report_id: 0,
            tick: 0,
            frame: 0,
            release: None,
            lookup: None,
            version,
        };
        if !setup && !MOTION_PREVIEW {
            a.restore_measurement(Self::saved_measurements());
            if !a.data[0].is_empty() {
                a.progress = 100;
                a.status = format!("{} · {}", a.alt, grade(&a.data));
                a.fresh_measurement = true;
            }
        }
        a
    }
    fn apply(&mut self, s: &str) {
        self.report_id = self.report_id.wrapping_add(1);
        #[cfg(feature = "terminal")]
        {
            self.terminal.toast_fx.page = 0;
        }
        let mut l = s.lines();
        self.progress = l.next().unwrap_or("0").parse().unwrap_or(0);
        self.status = l.next().unwrap_or("").into();
        self.fresh_measurement = false;
        if let Some(row) = l.next() {
            let Some((alt, _)) = row.split_once('|') else {
                return;
            };
            let data = parse(row);
            let when = l.next().unwrap_or_default();
            self.fresh_measurement = !data[0].is_empty();
            if self.alt != alt || self.data != data || self.when != when {
                self.alt = alt.into();
                self.data = data;
                self.reveal = Instant::now();
                self.when = when.into();
            }
        }
    }
    fn table(&mut self) {
        let path = vault().join("comparison.txt");
        self.populate_history(
            &profiles(&self.profile.root),
            &read(&path),
            saved_time(&path).unwrap_or_default(),
        );
        self.page = Table;
        self.offset = 0;
        self.toast = false;
        self.visible = true;
    }
    fn populate_history(&mut self, list: &[String], saved: &str, when: String) {
        self.pool = Pool::load(list);
        self.selected = None;
        // A bare profile name in a legacy comparison means launch failed, not
        // that this profile was absent from the scan. Never use the active
        // profile's unrelated measurements as results for that run.
        self.not_started = saved
            .lines()
            .filter(|line| !line.contains('|') && list.iter().any(|a| short(a) == *line))
            .map(str::to_owned)
            .collect();
        self.rows = list
            .iter()
            .map(|p| {
                let id = short(p);
                let data = saved
                    .lines()
                    .find(|line| line.split('|').next() == Some(id))
                    .map(parse)
                    .unwrap_or_default();
                (id.to_owned(), data)
            })
            .collect();
        let measured = self.rows.iter().filter(|(_, s)| !s[0].is_empty()).count();
        if measured > 0 || !self.not_started.is_empty() {
            self.history_stamp =
                format!("Последнее сравнение   /   {when}   ·   замеров {measured}");
            if !self.not_started.is_empty() {
                self.history_stamp
                    .push_str(&format!("   ·   не запущено {}", self.not_started.len()));
            }
        } else if let Some((_, data)) = self
            .rows
            .iter_mut()
            .find(|(id, _)| id == &self.alt && !self.data[0].is_empty())
        {
            *data = self.data.clone();
            self.history_stamp = format!("Последняя проверка   /   {}", self.when);
        } else {
            self.history_stamp = "Нет сохранённых замеров".into();
        }
        self.rows.sort_by_cached_key(|(_, s)| {
            let stats = ProfileStats::new(s);
            (
                s[0].is_empty(),
                !stats.qualified(s[0].len()),
                stats.unhealthy(),
                s[0].len() < 10,
                stats.score,
            )
        });
    }
    fn bars(&self, c: &mut Canvas, i: usize, register: bool) {
        let Some(s) = self.data.get(i) else {
            return;
        };
        let x = 24 + 292 * i as i32;
        let max_delay = self.data[..3]
            .iter()
            .flatten()
            .copied()
            .max()
            .unwrap_or(1)
            .max(1);
        let bars = s.len() as i32;
        for (j, &v) in s.iter().enumerate() {
            let j = j as i32;
            let xx = x + 158 + j * 112 / bars;
            let dx = (j + 1) * 112 / bars - j * 112 / bars;
            let h = bar_height(v, max_delay);
            let h = if self.look.motion {
                (h as f32
                    * (self.reveal.elapsed().as_secs_f32() * 3.2 - j as f32 * 0.04).clamp(0., 1.))
                    as i32
            } else {
                h
            };
            c.fill(xx, 293, dx - 3, 44, 22);

            if v < 0 {
                c.fill(xx, 334, dx - 3, 3, 95)
            } else {
                c.fill(xx, 337 - h, dx - 3, h, 238)
            }
            if register {
                c.target(xx, 293, dx, 44, &format!("bar{i}:{v}"))
            }
        }
    }
    fn logo(&self, c: &mut Canvas, page: Page) {
        if page == Compact {
            self.stars(c, 15, 9, 29)
        } else {
            self.stars(c, 25, 9, 34)
        }
    }
    fn refresh_logo(&self, c: &mut Canvas, page: Page) -> (i32, i32, i32, i32) {
        let region = if page == Compact {
            (7, 1, 43, 49)
        } else {
            (16, 1, 52, 53)
        };
        let (x, y, w, h) = region;
        c.fill(x, y, w, h, 0);
        self.logo(c, page);
        region
    }
    fn main_art(&self, c: &mut Canvas) {
        if self.look.art == 0 {
            self.art_at(c, 646, 68, 204)
        } else {
            self.art_at(c, 652, 71, 192)
        }
    }
    fn refresh_art(&self, c: &mut Canvas, page: Page) -> (i32, i32, i32, i32) {
        // Padding absorbs independent rounding of origin and size at fractional DPI.
        let region = match page {
            Main | Setup => (644, 66, 208, 174),
            Compact => (302, 57, 100, 83),
            Settings => (571, 71, 208, 174),
            Toast => (299, 41, 134, 112),
            _ => unreachable!(),
        };
        let (x, y, w, h) = region;
        c.fill(x, y, w, h, 0);
        match page {
            Main => self.main_art(c),
            Compact => self.art_at(c, 303, 58, 98),
            Settings => self.settings_art(c),
            Toast => self.art_at(c, 300, 42, 132),
            Setup => self.main_art(c),
            _ => unreachable!(),
        }
        region
    }
    fn main_status(&self, c: &mut Canvas) {
        let n = self.progress;
        let pct = if n < 0 {
            "[ ! ]".into()
        } else {
            format!("{n}%")
        };
        let info = c
            .hot
            .strip_prefix("bar")
            .and_then(|s| s.split_once(':'))
            .and_then(|(i, x)| Some((SERVICES.get(i.parse::<usize>().ok()?)?, x)))
            .map(|(service, x)| {
                format!(
                    "{}  /  {}",
                    service,
                    if x == "-1" {
                        "Ошибка".to_owned()
                    } else {
                        format!("{x} мс")
                    }
                )
            });
        c.label(
            26,
            456,
            if self.timer.seconds().is_some() {
                700
            } else {
                778
            },
            15,
            if c.hot == "rating" {
                "Качество из 100 · выше лучше. Исходный балл — в замерах."
            } else {
                info.as_deref().unwrap_or(&self.status)
            },
        );
        self.timer.draw(c);
        c.text((834, 456, 53, 15), &pct, 255, true, false, 2);
        prog(c, 24, 490, 864, n);
    }
    fn expected_samples(&self) -> Option<usize> {
        // A batch status contains profile counts. Until a new sample arrives
        // the cards still show the last measurement and its own denominator.
        if self.work.is_none() || self.progress >= 100 || !self.fresh_measurement {
            return None;
        }
        self.status
            .rsplit_once(" из ")
            .and_then(|(_, n)| n.parse().ok())
            .filter(|n| [2, 3, 5, 10].contains(n))
    }
    fn main_metrics(&self, c: &mut Canvas) {
        let stats = ProfileStats::new(&self.data);
        let g = stats.grade();
        self.profile_title(c, 23, 95, 290, 65);
        c.label(28, 167, 290, 18, g);
        Self::meter(c, 376, 162, 133, stats.quality());
        if !self.when.is_empty() {
            c.text(
                (29, 207, 390, 13),
                &format!("Медиана HTTPS   /   {}", self.when),
                195,
                true,
                false,
                0,
            )
        }
        for (i, ((name, s), lane)) in SERVICES
            .into_iter()
            .zip(&self.data)
            .zip(&stats.lanes)
            .enumerate()
        {
            let x = 24 + 292 * i as i32;
            c.fill(x, 248, 280, 136, 12);
            c.fill(x, 248, 280, 1, 100);
            c.text((x + 11, 257, 127, 15), name, 255, true, true, 0);
            c.text(
                (x + 197, 258, 70, 13),
                &format!(
                    "{} / {}",
                    lane.good,
                    self.expected_samples().unwrap_or(s.len().max(1))
                ),
                218,
                true,
                false,
                2,
            );
            c.t(x + 10, 294, 134, 26, &unit(lane.median));
            c.text(
                (x + 11, 352, 200, 13),
                &format!(
                    "{}   {}",
                    if i == 2 {
                        "Джиттер"
                    } else {
                        "Разброс"
                    },
                    unit(lane.variation(i == 2))
                ),
                219,
                true,
                false,
                0,
            );
            self.bars(c, i, true);
        }
    }
    fn compact_metrics(&self, c: &mut Canvas) {
        let stats = ProfileStats::new(&self.data);
        self.profile_title(c, 18, 63, 149, 40);
        Self::meter(c, 172, 68, 112, stats.quality());
        c.label(20, 113, 280, 16, stats.grade());
        for (i, (n, lane)) in SERVICES.into_iter().zip(&stats.lanes).enumerate() {
            let x = 18 + i as i32 * 134;
            c.fill(x, 151, 126, 60, 17);
            c.t(x + 8, 156, 115, 13, n);
            c.t(x + 8, 178, 115, 18, &unit(lane.median));
        }
    }
    fn compact_status(&self, c: &mut Canvas) {
        c.label(18, 220, 395, 14, &self.status);
        prog(c, 18, 249, 394, self.progress);
    }
    fn setup_status(&self, c: &mut Canvas) {
        c.label(24, 467, 864, 14, &self.status);
        prog(c, 24, 505, 864, self.progress);
    }
    fn toast_opacity(&self, now: Instant) -> u8 {
        if !self.look.motion {
            return 255;
        }
        let a = now
            .saturating_duration_since(self.appeared)
            .as_millis()
            .min(220);
        let b = self
            .until
            .map_or(220, |e| e.saturating_duration_since(now).as_millis());
        (a.min(b) * 255 / 220) as u8
    }
    fn toast_metrics(&self, c: &mut Canvas) {
        let stats = ProfileStats::new(&self.data);
        let busy = self.work.is_some();
        let g = stats.grade();
        let progress = self.progress;
        let show = self.fresh_measurement && progress > 0;
        let name = self
            .status
            .strip_suffix(" · проверка сервисов")
            .or_else(|| {
                self.status
                    .strip_prefix("Подбор ")
                    .and_then(|s| s.split_once(" · ").map(|v| v.1))
            })
            .filter(|n| profile_id(n))
            .unwrap_or(&self.alt);
        let msg = self
            .status
            .strip_prefix(name)
            .and_then(|s| s.strip_prefix(" · "))
            .unwrap_or(&self.status);
        let expected = msg
            .rsplit_once(" из ")
            .and_then(|(_, n)| n.parse::<usize>().ok())
            .filter(|n| [2, 3, 5, 10].contains(n))
            .unwrap_or(self.data[0].len());
        let desc = if progress == 0 && self.status.contains("сеть") {
            "Проверка начнётся после подключения".to_owned()
        } else if progress == 100 && show {
            let result = match msg {
                "Все тесты пройдены" => "Все сервисы доступны",
                other => other,
            };
            if result == g {
                g.to_owned()
            } else {
                format!("{result} · {g}")
            }
        } else if msg.starts_with("YouTube ") {
            "Завершаю замеры…".into()
        } else if let Some(step) = msg.strip_prefix("Проверка · ") {
            format!("Проверка сервисов · {step}")
        } else if let Some(count) = msg
            .strip_prefix("Подбор ")
            .and_then(|s| s.split_once(" · "))
        {
            format!("Подбор профиля · {}", count.0)
        } else {
            msg.to_owned()
        };
        let done = progress == 100 && show;
        #[cfg(feature = "terminal")]
        let (classic, tone, percent) = if self.terminal.enabled {
            (false, c.accent, self.display_percent())
        } else {
            (true, 245, progress)
        };
        #[cfg(not(feature = "terminal"))]
        let (classic, tone, percent) = (true, 245, progress);
        let pct = if done {
            format!("{} / 100", stats.quality())
        } else if progress < 0 {
            "[ × ]".into()
        } else if progress == 0 {
            "Ожидание".into()
        } else {
            format!("{percent}%")
        };
        c.text((222, 9, 165, 15), &pct, tone, true, true, 2);
        if classic {
            c.text((18, 46, 279, 20), name, 255, true, true, 0);
        }
        for (i, ((name, v), lane)) in SERVICES
            .into_iter()
            .zip(&self.data)
            .zip(&stats.lanes)
            .enumerate()
        {
            let y = 76 + i as i32 * 21;
            c.t(18, y, 94, 14, name);

            let n = if show {
                unit(lane.median)
            } else {
                "—".into()
            };
            c.text((108, y, 64, 14), &n, 255, true, true, 2);
            let delta = if show && v.len() >= 2 {
                format!(
                    "{} {}",
                    if i == 2 { "J" } else { "Δ" },
                    lane.variation(i == 2)
                )
            } else {
                "—".into()
            };
            c.text((180, y, 58, 14), &delta, 220, true, false, 2);
            let ratio = if show {
                format!("{}/{}", lane.good, if done { v.len() } else { expected })
            } else {
                "—".into()
            };
            c.text((242, y, 52, 14), &ratio, 225, true, false, 2);
        }
        let proxy = format!(
            "TGWS  ·  {}",
            if progress == 0
                || self.tg_status.is_empty()
                || ((busy || self.login.proxy.is_some()) && !self.proxy_fresh)
            {
                "Ожидание"
            } else {
                &self.tg_status
            }
        );
        #[cfg(feature = "terminal")]
        if self.terminal.enabled {
            self.toast_footer(c, name, &proxy, &desc);
            return;
        }
        c.text((18, 153, 410, 13), &proxy, 207, true, false, 0);
        c.text(
            (
                18,
                176,
                412,
                if desc.chars().count() > 47 { 14 } else { 16 },
            ),
            &desc,
            255,
            false,
            true,
            0,
        );
        if progress > 0 {
            prog(c, 18, 206, 412, progress)
        } else {
            c.fill(18, 206, 412, 3, 44)
        }
    }
    // The full and incremental paths use the same drawing functions. Clear the
    // old text first, including space left by shorter numbers and profile names.
    fn refresh_report(
        &self,
        c: &mut Canvas,
        page: Page,
        samples: bool,
        mut present: impl FnMut(&Canvas, (i32, i32, i32, i32)),
    ) {
        let areas: &[_] = match page {
            Main if samples => &[
                (24, 452, 864, 43),
                (22, 94, 300, 103),
                (374, 159, 138, 38),
                (26, 204, 397, 25),
                (24, 248, 864, 136),
            ],
            Main => &[(24, 452, 864, 43)],
            Compact if samples => &[(17, 218, 398, 36), (16, 61, 285, 77), (18, 151, 394, 60)],
            Compact => &[(17, 218, 398, 36)],
            Setup => &[(23, 464, 867, 46)],
            Toast => &[(221, 7, 168, 24), (16, 44, 282, 98), (16, 153, 416, 58)],
            _ => unreachable!(),
        };
        for &(x, y, w, h) in areas {
            c.fill(x, y, w, h, 0);
        }
        if samples && matches!(page, Main | Compact) {
            // Profile ratings and bar hover values are registered by the shared renderer.
            c.hits
                .retain(|(_, id)| id != "rating" && !id.starts_with("bar"));
            if page == Main {
                self.main_metrics(c);
            } else {
                self.compact_metrics(c);
            }
        }
        match page {
            Main => self.main_status(c),
            Compact => self.compact_status(c),
            Setup => self.setup_status(c),
            Toast => self.toast_metrics(c),
            _ => unreachable!(),
        }
        for &area in areas {
            present(c, area);
        }
    }
    fn render(&self, c: &mut Canvas, page: Page) {
        c.start();
        #[cfg(feature = "terminal")]
        if self.terminal.enabled && self.terminal_page(c, page) {
            return;
        }
        let busy = self.work.is_some();
        let n = self.progress;
        if page != Toast {
            let close_x = page.size().0 - 65;
            c.window_button(close_x - 44, 6, 40, "min");
            if page.returns_back() {
                c.window_button(close_x, 6, 40, "back");
            } else {
                c.window_button(close_x, 6, 40, "close")
            }
        }
        match page {
            #[cfg(feature = "terminal")]
            Support => self.report_page(c),
            #[cfg(feature = "terminal")]
            Service | Monitor | Selection => self.controls_page(c, page),
            Compact => self.compact_view(c),
            Settings => self.appearance(c),
            Main => {
                self.logo(c, page);
                c.text((69, 15, 155, 17), NAME, 255, true, true, 0);
                c.text(
                    (229, 17, 85, 14),
                    &format!("v{VERSION}"),
                    187,
                    true,
                    false,
                    0,
                );
                c.button((482, 6, 164, 40), "Выбрать папку…", "folders", 2);
                c.button((658, 6, 133, 40), "Настройки", "settings", 2);

                c.fill(24, 55, 864, 1, 80);
                c.text(
                    (28, 75, 260, 14),
                    "ПРОФИЛЬ   /   HTTPS",
                    188,
                    true,
                    false,
                    0,
                );
                c.t(440, 72, 92, 14, &clock()[6..]);
                c.button((376, 112, 133, 36), "Замеры  →", "details", 0);
                self.main_metrics(c);
                if let Some(tag) = &self.release {
                    c.fill(622, 86, 243, 133, 18);
                    c.fill(622, 86, 243, 1, 145);
                    c.text((637, 99, 190, 13), "ОБНОВЛЕНИЕ", 198, true, false, 0);
                    c.button((825, 88, 38, 34), "↗", "releases", 2);
                    c.text(
                        (637, 126, 214, 17),
                        &format!("happy zapret {tag}"),
                        255,
                        true,
                        true,
                        0,
                    );
                    c.button(
                        (637, 164, 133, 38),
                        if busy {
                            "Проверка…"
                        } else {
                            "Обновить"
                        },
                        if busy { "" } else { "self" },
                        1,
                    );
                    c.button((773, 164, 79, 38), "Позже", "later", 2);
                } else {
                    self.main_art(c);
                }
                let focus = self.look.art == 0 && self.release.is_none();
                for x in if focus { [628, 860] } else { [612, 876] } {
                    for y in [56, 226] {
                        c.t(x, y, 13, 14, "+")
                    }
                }
                c.fill(24, 396, 864, 48, 13);
                c.text((42, 400, 180, 15), "TGWSPROXY", 255, true, true, 0);
                c.text((42, 421, 310, 12), &self.tg_version, 232, true, false, 0);
                c.label(300, 411, 462, 14, &self.tg_status);
                c.button(
                    (773, 402, 106, 38),
                    if self.tg_version.contains("доступна") {
                        "Обновить ↗"
                    } else {
                        "Релизы ↗"
                    },
                    "tg",
                    2,
                );
                self.main_status(c);
                c.button(
                    (24, 512, 280, 42),
                    "Проверить сейчас",
                    if busy { "" } else { "check" },
                    1,
                );
                if busy {
                    c.button((316, 512, 280, 42), "Отменить", "cancel", 0)
                } else {
                    c.button((316, 512, 176, 42), "Подобрать профиль", "scan", 0);
                    c.button((504, 512, 40, 42), "", "connected", 0);
                    // Wi-Fi arcs in logical pixels, independent of the installed font.
                    for radius in [10_i32, 16] {
                        for dx in -(radius * 3 / 4)..=radius * 3 / 4 {
                            let dy = ((radius * radius - dx * dx) as f64).sqrt().round() as i32;
                            c.fill(524 + dx, 540 - dy, 1, 2, 245);
                        }
                    }
                    c.fill(522, 538, 4, 4, 245);
                    c.button((556, 512, 40, 42), "", "history", 0);
                    for i in -12i32..=12 {
                        let h = (8. * (1. - (i as f64 / 12.).powi(2))).round() as i32;
                        for y in [533 - h, 533 + h] {
                            c.fill(576 + i, y, 1, 2, 238)
                        }
                        if i.abs() < 4 {
                            c.fill(576 + i, 530, 1, 7, 245)
                        }
                    }
                }
                c.button(
                    (608, 512, 280, 42),
                    "Обновления",
                    if busy { "" } else { "updates" },
                    0,
                );
                let auto = if self.auto {
                    "[×]  автозапуск"
                } else {
                    "[ ]  автозапуск"
                };
                for (i, (label, id)) in [
                    (auto, "auto"),
                    ("журнал ↗", "log"),
                    ("папка zapret ↗", "root"),
                    ("clear pool", "clear_pool"),
                ]
                .into_iter()
                .enumerate()
                {
                    c.button((24 + 219 * i as i32, 561, 207, 39), label, id, 2);
                }
            }
            Toast => {
                let (w, h) = Toast.size();
                if self.notice.is_none() || self.login.notice {
                    c.target(0, 0, w, h, "open");
                }
                c.icon(16, 6, 25);
                c.window_button(397, 2, 34, "dismiss");
                c.fill(18, 39, 412, 1, 77);
                self.art_at(c, 300, 42, 132);
                if let Some([title, line, hint]) = &self.notice {
                    c.t(48, 9, 325, 15, "happy zapret  /  мониторинг");
                    c.text((18, 62, 275, 18), title, 255, false, true, 0);
                    self.notice_text(c, line);
                    c.fill(18, 165, 412, 1, 77);
                    c.text((18, 177, 412, 15), hint, 255, false, true, 0);
                    return;
                }
                c.t(48, 9, 175, 15, NAME);
                self.toast_metrics(c);
            }
            Setup => {
                self.logo(c, page);
                c.text((69, 15, 155, 17), NAME, 255, true, true, 0);
                c.text(
                    (229, 17, 192, 14),
                    &format!("setup  /  v{VERSION}"),
                    187,
                    true,
                    false,
                    0,
                );
                c.fill(24, 55, 864, 1, 80);
                let upgrade = self.setup_version.is_some();
                let verb = if !upgrade {
                    "Установить"
                } else if newer(VERSION, self.setup_version.as_deref().unwrap_or_default()) {
                    "Обновить"
                } else {
                    "Восстановить"
                };
                let head = if self.installed {
                    "Всё готово".to_owned()
                } else {
                    format!("{verb} happy zapret")
                };
                c.text((24, 96, 636, 30), &head, 255, false, true, 0);
                let lines = if self.installed {
                    ["Ярлыки добавлены на рабочий стол", "и в меню «Пуск»."]
                } else if upgrade {
                    [
                        "Сохраним профиль и настройки. Обновится",
                        "приложение и его ярлыки.",
                    ]
                } else {
                    [
                        "Проверка соединения, сравнение профилей",
                        "и запуск из трея.",
                    ]
                };
                for (i, t) in lines.iter().enumerate() {
                    c.label(27, 154 + i as i32 * 21, 503, 15, t)
                }
                self.main_art(c);
                for x in [612, 876] {
                    for y in [56, 226] {
                        c.t(x, y, 14, 14, "+")
                    }
                }
                c.fill(24, 248, 864, 74, 13);
                c.t(39, 259, 592, 13, "ZAPRET   /   ИСТОЧНИК СБОРКИ");
                c.label(
                    39,
                    286,
                    636,
                    14,
                    if self.choice.is_empty() {
                        "Скачать zapret 2.0.0 с GitHub"
                    } else {
                        &self.choice
                    },
                );
                c.button((728, 266, 143, 39), "Изменить…", "folders", 0);
                c.button(
                    (24, 340, 426, 41),
                    if self.auto {
                        "[×]  Запускать при входе"
                    } else {
                        "[ ]  Запускать при входе"
                    },
                    "auto",
                    0,
                );
                let exists = self.setup_proxy;
                c.button(
                    (462, 340, 426, 41),
                    if exists {
                        "[+]  TGWSProxy уже есть"
                    } else if self.tg {
                        "[×]  Установить TGWSProxy"
                    } else {
                        "[ ]  Установить TGWSProxy"
                    },
                    if exists { "" } else { "proxy" },
                    0,
                );
                c.label(
                    24,
                    406,
                    864,
                    14,
                    "windows запросит права администратора для установки и настройки задач.",
                );
                self.setup_status(c);
                c.t(24, 553, 230, 13, "WINDOWS x64");
                c.button(
                    (578, 542, 310, 44),
                    &format!(
                        "{}   →",
                        if self.installed {
                            "Открыть happy zapret"
                        } else if busy {
                            "Установка…"
                        } else {
                            verb
                        }
                    ),
                    "install",
                    1,
                )
            }
            Updates => {
                c.t(24, 16, 300, 16, "ОБНОВЛЕНИЯ");
                c.fill(24, 55, 864, 1, 80);
                c.t(24, 84, 475, 24, &format!("happy zapret   /   v{VERSION}"));
                c.label(24, 134, 864, 14, &self.status);
                if busy {
                    prog(c, 24, 172, 864, n);
                    c.button((24, 195, 426, 48), "Обновляю…", "", 1)
                } else if let Some(tag) = &self.release {
                    c.button((24, 195, 426, 48), &format!("Обновить до {tag}"), "self", 1)
                } else if self.lookup.is_some() {
                    c.button((24, 195, 426, 48), "Проверяю…", "", 1)
                } else {
                    c.button((24, 195, 426, 48), "Проверить версию", "lookup", 1)
                }
                c.button((462, 195, 426, 48), "Релизы на GitHub ↗", "releases", 0);
                c.fill(24, 271, 864, 1, 80);
                c.t(24, 300, 722, 13, "SHA-256  /  для установки из файла");
                c.button(
                    (24, 346, 645, 48),
                    if self.hash.is_empty() {
                        "Вставить SHA-256 из буфера"
                    } else {
                        &self.hash
                    },
                    "paste",
                    0,
                );
                c.button((681, 346, 207, 48), "Выбрать файл…", "local", 0);
                c.label(
                    24,
                    413,
                    798,
                    14,
                    "Сверьте SHA-256 установщика со значением из описания релиза.",
                );
                c.fill(24, 454, 864, 1, 80);
                c.t(24, 493, 386, 16, "zapret  /  TGWSProxy");
                c.label(
                    24,
                    529,
                    426,
                    14,
                    &format!(
                        "zapret {}    ·    TGWSProxy {}",
                        self.version, self.tg_version
                    ),
                );
                c.button((462, 502, 426, 48), "Проверить компоненты", "latest", 0)
            }
            Folders => {
                c.t(26, 17, 460, 17, "ZAPRET   /   ВЫБОР ПАПКИ");
                c.fill(24, 55, 864, 1, 80);
                c.label(
                    26,
                    80,
                    790,
                    14,
                    "Выберите найденную сборку или укажите её папку вручную.",
                );
                for (i, p) in self.dirs.iter().enumerate().skip(self.offset).take(8) {
                    c.button(
                        (24, 120 + 48 * (i - self.offset) as i32, 864, 42),
                        &p.display().to_string(),
                        &format!("dir{i}"),
                        0,
                    )
                }
                c.fill(24, 517, 864, 1, 80);
                c.button((24, 542, 426, 42), "Обзор…", "browse", 1);
                if self.setup {
                    c.button((462, 542, 426, 42), "Скачать с GitHub", "download", 0)
                }
            }
            Details => self.details(c),
            Diag => self.diagnostic(c),
            Table => {
                self.views(c, Table);
                c.button(
                    (450, 10, 130, 36),
                    if cfg!(feature = "terminal") {
                        if self.tails {
                            "[ p95 ] ⇄"
                        } else {
                            "[ медианы ] ⇄"
                        }
                    } else if self.tails {
                        "P95  ⇄"
                    } else {
                        "Медианы  ⇄"
                    },
                    "tails",
                    if cfg!(feature = "terminal") { 2 } else { 0 },
                );
                let mut hint = format!(
                    "{}    ·    {}–{} из {}",
                    self.history_stamp,
                    (self.offset + 1).min(self.rows.len()),
                    (self.offset + PROFILE_ROWS).min(self.rows.len()),
                    self.rows.len()
                );
                let xs = [34, 205, 356, 434, 512, 600, 667, 735, 818];
                for (x, t) in xs.into_iter().zip([
                    "Профиль",
                    if cfg!(feature = "terminal") {
                        "скрытый пул"
                    } else {
                        "hidden pool"
                    },
                    "YouTube",
                    "Discord",
                    "Cloudflare",
                    "Джиттер",
                    "Успех",
                    "Из 100",
                    "Выбор",
                ]) {
                    c.text((x, 95, 96, 13), t, 207, true, false, 0)
                }
                for (i, (a, s)) in self
                    .rows
                    .iter()
                    .enumerate()
                    .skip(self.offset)
                    .take(PROFILE_ROWS)
                {
                    let y = 120 + 34 * (i - self.offset) as i32;
                    let active = a == short(&self.profile.alt);
                    let hot = c.hot == format!("row{i}") || c.hot == format!("pick{i}");
                    if hot && !s[0].is_empty() {
                        hint = format!(
                            "{}    ·    {a}   /   {} серий   ·   успех {}",
                            self.history_stamp,
                            s[0].len(),
                            stability(s)
                        );
                    }
                    c.fill(
                        24,
                        y,
                        864,
                        33,
                        if hot {
                            52
                        } else if cfg!(feature = "terminal") {
                            if active {
                                30
                            } else if i % 2 == 0 {
                                10
                            } else {
                                0
                            }
                        } else if i == 0 {
                            35
                        } else if i % 2 == 0 {
                            17
                        } else {
                            7
                        },
                    );
                    let badge = self.pool.badge(a);
                    c.text(
                        (xs[1], y + 7, 146, 13),
                        badge.as_deref().unwrap_or("—"),
                        if badge.is_some() { 248 } else { 110 },
                        true,
                        false,
                        0,
                    );
                    if !s[0].is_empty() || badge.is_some() {
                        c.target(24, y, 766, 33, &format!("row{i}"));
                    }
                    c.t(
                        34,
                        y + 6,
                        168,
                        if a.len() > 16 { 12 } else { 14 },
                        &format!(
                            "{a}{}{}",
                            if s[0].len() >= 10 { " ★" } else { "" },
                            if active { " •" } else { "" }
                        ),
                    );
                    if s[0].is_empty() {
                        c.text(
                            (xs[2], y + 6, 200, 15),
                            if self.not_started.contains(a) {
                                "не запущен"
                            } else if self.pool.contains(a) {
                                if self.pool.skipped(a) {
                                    "пропущен"
                                } else {
                                    "не запущен"
                                }
                            } else {
                                "нет замеров"
                            },
                            170,
                            true,
                            false,
                            0,
                        );
                    } else {
                        let stats = ProfileStats::new(s);
                        for ((&x, lane), samples) in
                            xs.iter().skip(2).zip(&stats.lanes).zip(s.iter())
                        {
                            c.t(
                                x,
                                y + 6,
                                76,
                                14,
                                &format!(
                                    "{}{}",
                                    val(if self.tails { lane.p95 } else { lane.median }),
                                    if samples.contains(&-1) { " !" } else { "" }
                                ),
                            )
                        }
                        c.t(xs[5], y + 6, 64, 14, &val(stats.lanes[2].jitter));
                        c.t(xs[6], y + 6, 65, 14, &stability(s));
                        let eligible = stats.qualified(s[0].len());
                        if hot && !eligible {
                            hint = format!("{a}   ·   нет подтверждения   ·   откройте замеры");
                        }
                        c.t(
                            xs[7],
                            y + 6,
                            48,
                            14,
                            &format!(
                                "{}{}",
                                val(stats.quality()),
                                if eligible { "" } else { " !" }
                            ),
                        );
                    }
                    let pick = format!("pick{i}");
                    #[cfg(feature = "terminal")]
                    if self.terminal.enabled {
                        let here = active && !self.terminal.stopped && !self.terminal.unknown;
                        if here {
                            c.text(
                                (784, y + 6, 100, 14),
                                "[ активен ]",
                                c.accent,
                                true,
                                true,
                                1,
                            )
                        } else if !s[0].is_empty() || self.pool.contains(a) || active {
                            c.link(
                                784,
                                y + 1,
                                100,
                                31,
                                "выбрать",
                                if self.action_blocked(&pick) {
                                    ""
                                } else {
                                    &pick
                                },
                            );
                        }
                        continue;
                    }
                    c.button(
                        (790, y + 2, 92, 29),
                        if active {
                            "Активен"
                        } else if s[0].is_empty() && !self.pool.contains(a) {
                            "—"
                        } else {
                            "Выбрать"
                        },
                        if active || (s[0].is_empty() && !self.pool.contains(a)) {
                            ""
                        } else {
                            &pick
                        },
                        if i == 0 { 1 } else { 2 },
                    )
                }
                #[cfg(feature = "terminal")]
                if self.terminal.enabled {
                    c.text((34, 66, 748, 14), &hint, 192, true, false, 0);
                    if self.offset > 0 {
                        c.link(782, 60, 46, 30, "[↑]", "prevrows");
                    }
                    if self.offset + PROFILE_ROWS < self.rows.len() {
                        c.link(832, 60, 46, 30, "[↓]", "nextrows");
                    }
                    c.rule(34, 535, 844);
                    c.text(
                        (34, 561, 605, 14),
                        "★ финалист   ! есть ошибки   ·   строка открывает замеры",
                        203,
                        true,
                        false,
                        0,
                    );
                    c.primary(677, 550, 201, 38, "оставить текущий", "close");
                    return;
                }
                c.label(25, 65, 748, 14, &hint);
                if self.rows.len() > PROFILE_ROWS {
                    if self.offset > 0 {
                        c.button((788, 62, 46, 26), "↑", "prevrows", 0);
                    }
                    if self.offset + PROFILE_ROWS < self.rows.len() {
                        c.button((842, 62, 46, 26), "↓", "nextrows", 0);
                    }
                }
                c.label(24,527,864,13,"★ Финалист   ·   ! Есть ошибки   ·   Колесо мыши — прокрутка   ·   Нажмите на строку для подробностей.");
                c.label(
                    24,
                    559,
                    505,
                    14,
                    &format!("При закрытии останется {}", short(&self.profile.alt)),
                );
                c.button((681, 550, 207, 38), "Оставить текущий", "close", 0)
            }
        }
    }
}

#[cfg(feature = "terminal")]
include!("terminal.rs");
include!("login_ui.rs");
include!("actions.rs");
include!("views.rs");
include!("appearance.rs");
include!("menu.rs");
#[cfg(feature = "motion-preview")]
#[path = "preview_icon.rs"]
mod preview_icon;
#[path = "tray_popup.rs"]
mod tray_popup;
include!("watch_ui.rs");
fn tray() -> HWND {
    // SAFETY: The class name is NUL-terminated and lives through the call.
    unsafe { FindWindowW(w("HappyZapret.Idle").as_ptr(), null()) }
}
fn stop_tray() {
    // SAFETY: WM_CLOSE carries no borrowed data. Windows validates the HWND
    // if the tray has already exited between lookup and posting.
    unsafe {
        let h = tray();
        if !h.is_null() {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    }
}
const SIGNAL: u32 = WM_APP + 10;
const REFIT_DISPLAY: u32 = WM_APP + 11;
const CLEAR_FOCUS: u32 = WM_APP + 12;
unsafe extern "system" fn proc(h: HWND, m: u32, a: usize, b: isize) -> isize {
    // Explorer may send callbacks directly, bypassing GetMessage.
    #[cfg(feature = "motion-preview")]
    if MOTION_PREVIEW && preview_icon::dispatch(h, m, a, b) {
        return 0;
    }
    if m == WM_MOUSEACTIVATE && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE != 0 {
        return MA_NOACTIVATE as isize;
    }
    if matches!(m, WM_DPICHANGED | WM_DISPLAYCHANGE) {
        // Refresh the backing bitmap on the GUI thread after the monitor change.
        PostMessageW(h, REFIT_DISPLAY, 0, 0);
        return 0;
    }
    if m == WM_KILLFOCUS {
        PostMessageW(h, CLEAR_FOCUS, 0, 0);
    }
    // A minimized window polls infrequently. Resume promptly on restore.
    if m == WM_SIZE
        && a == SIZE_RESTORED as usize
        && IsWindowVisible(h) != 0
        && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW != 0
    {
        SetTimer(h, 1, 16, None);
    }
    if m == WM_CLOSE {
        PostMessageW(h, SIGNAL, 5, 0);
        return 0;
    }
    DefWindowProcW(h, m, a, b)
}
// The first ShowWindow call can inherit SW_SHOWNORMAL from the launcher.
// Position and reveal the notification without ever activating it.
unsafe fn show_toast(h: HWND) -> bool {
    SetWindowPos(
        h,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    ) != 0
}
#[cfg(test)]
pub(crate) unsafe fn composition_test_window() -> HWND {
    create("HappyZapret.HiddenComposition", false)
}
unsafe fn create(cls: &str, pop: bool) -> HWND {
    let name = w(cls);
    let mut wc = WNDCLASSW::default();
    wc.hInstance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
    wc.lpfnWndProc = Some(proc);
    wc.lpszClassName = name.as_ptr();
    wc.hIcon = LoadIconW(wc.hInstance, 1usize as _);
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED
            | if pop {
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST
            } else {
                WS_EX_APPWINDOW
            },
        name.as_ptr(),
        w(if MOTION_PREVIEW {
            "happy zapret · ASCII test"
        } else {
            NAME
        })
        .as_ptr(),
        WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        wc.hInstance,
        null(),
    );
    if !hwnd.is_null() {
        own_window_corners(hwnd);
    }
    hwnd
}
// Use capture instead of a modal caption drag, so WM_TIMER stays in our event loop.
#[derive(Default)]
struct Drag(Option<(i32, i32)>);
impl Drag {
    unsafe fn begin(&mut self, h: HWND, pt: POINT) {
        let mut rect = RECT::default();
        if GetWindowRect(h, &mut rect) != 0 {
            SetCapture(h);
            if GetCapture() == h {
                self.0 = Some((pt.x - rect.left, pt.y - rect.top));
            }
        }
    }
    unsafe fn handle(&mut self, h: HWND, msg: &MSG) -> bool {
        let Some((dx, dy)) = self.0 else { return false };
        if GetCapture() != h {
            self.0 = None;
            return false;
        }
        if msg.message == WM_LBUTTONUP || msg.wParam & 1 == 0 {
            ReleaseCapture();
            self.0 = None;
        } else {
            SetWindowPos(
                h,
                null_mut(),
                msg.pt.x - dx,
                msg.pt.y - dy,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        true
    }
}
// Own both HWNDs before any fallible setup or rendering. A fullscreen
// transition can replace the popup, so its owner follows the current HWND.
struct UiWindow(HWND);
impl Drop for UiWindow {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: created and dropped on the same thread, after all
            // composition targets bound to this window have been released.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
}

pub fn run(mode: &str) -> Result<()> {
    let entered = Instant::now();
    let offline = cfg!(test) || MOTION_PREVIEW;
    let mode = if offline { "" } else { mode };
    // Capture the offer before wait-for-window, renderer and tray setup.
    // A later publication must not inherit an earlier key press.
    let offer_signal = if mode == "/accept" && !cfg!(test) {
        search::pending_ticket().map_or(0, |t| t.signal())
    } else {
        0
    };
    if !MOTION_PREVIEW {
        support::init();
    }
    // SAFETY: the message loop and its windows are confined to this thread.
    // Local guards outlive their messages and release resources on early exits.
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(-4isize as _);
        let composition = UiComposition::new();
        // The renderer must never determine whether a downloaded EXE runs setup.
        // The interactive harness and the standalone demo are read-only windows.
        let setup = !offline
            && (!same(&env::current_exe()?, &exe())
                || Profile::load().is_err()
                || read(vault().join("ready")).trim() != sid()?);
        ensure!(
            !setup || !tray_background(mode),
            "фоновый запуск требует исправной установки"
        );
        let cls = if MOTION_PREVIEW {
            "HappyZapret.AsciiMotionPreview"
        } else if offline {
            "HappyZapret.IsolatedPreview"
        } else if setup {
            "HappyZapret.Setup2"
        } else {
            "HappyZapret.Main2"
        };
        let mux = Handle(CreateMutexW(null(), 0, w(format!(r"Local\{cls}")).as_ptr()));
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        ensure!(!mux.0.is_null(), "Не удалось проверить запуск приложения");
        if exists {
            ensure!(!MOTION_PREVIEW, "Окно ASCII test уже открыто.");
            ensure!(
                !offline,
                "Закройте главное окно happy zapret перед тестом интерфейса."
            );
            for _ in 0..40 {
                let h = FindWindowW(w(cls).as_ptr(), null());
                if !h.is_null() {
                    tray_popup::forward_activation(h, mode);
                }
                if !h.is_null()
                    && PostMessageW(
                        h,
                        SIGNAL,
                        match mode {
                            "/startup" => 10,
                            "/welcome" => 11,
                            "/monitor" => 8,
                            "/accept" => 9,
                            "/menu" => 6,
                            "/resume" => 7,
                            "/traycheck" => 2,
                            "/trayscan" => 3,
                            "/trayexit" => 4,
                            _ => 1,
                        },
                        offer_signal,
                    ) != 0
                {
                    return Ok(());
                }
                thread::sleep(ms(50))
            }
            bail!("Запущенное окно не приняло команду. Повторите через несколько секунд.");
        }
        if mode == "/trayexit" {
            stop_tray();
            return Ok(());
        }
        if setup && mode == "/startup" {
            return Ok(());
        }
        let main_window = UiWindow(create(cls, false));
        let h = main_window.0;
        ensure!(!h.is_null(), "Не удалось создать главное окно");
        let mut popup = UiWindow(create(toast_surface::CLASS, true));
        ensure!(!popup.0.is_null(), "Не удалось создать окно уведомления");
        let mut tray_menu: Option<tray_popup::Popup> = None;
        #[cfg(feature = "motion-preview")]
        let _preview_icon = if MOTION_PREVIEW {
            Some(preview_icon::Icon::install(h))
        } else {
            None
        };
        let mut tray_pending = None;
        if !offline && !setup && tray().is_null() {
            hidden(vault().join("happy-tray.exe")).spawn()?;
            tray_pending = Some(Instant::now());
        }
        let mut app = App::new(setup);
        #[cfg(feature = "terminal")]
        {
            app.terminal.offline = offline;
            app.start_terminal();
            #[cfg(test)]
            if std::env::var("HZ_UI_TEST_RENDERER").as_deref() == Ok("legacy") {
                app.terminal.enabled = false;
            }
        }
        #[cfg(feature = "terminal")]
        let terminal = app.terminal.enabled;
        #[cfg(not(feature = "terminal"))]
        let terminal = false;
        if !offline && !setup && tray_pending.is_none() && mode != "/startup" {
            app.configure_tray()?;
        }
        if mode == "/startup" {
            tray_pending.get_or_insert(Instant::now());
        }
        app.visible = setup
            || !matches!(
                mode,
                "/monitor" | "/accept" | "/startup" | "/traycheck" | "/menu" | "/resume"
            );
        let mut page = app.page;
        let mut minimized_since = None;
        let mut painted = None;
        let mut painted_second = None;
        let mut painted_elapsed = None;
        let mut painted_report = None;
        let mut painted_samples = None;
        #[cfg(feature = "terminal")]
        let mut painted_offer = None;
        let mut growing = false;
        #[cfg(feature = "terminal")]
        let mut painted_effects = None;
        #[cfg(feature = "terminal")]
        let mut toast_frame = None;
        #[cfg(feature = "terminal")]
        let mut painted_meter = None;
        #[cfg(feature = "terminal")]
        let mut painted_toast_meter = None;
        let mut main_canvas: Option<Canvas> = None;
        let mut toast_canvas: Option<Canvas> = None;
        let mut main_surface = Surface::default();
        let mut toast_surface = toast_surface::ToastSurface::default();
        let mut last_toast = None;
        let mut toast_opaque = false;
        let mut painted_notice = None;
        let mut shown = false;
        let animation_start = Instant::now();
        let mut was_open = false;
        let mut start = (!setup && matches!(mode, "/startup" | "/welcome")).then(Instant::now);
        if start.is_some() {
            app.toast = true;
            app.login.started = Some(entered);
            app.login.mark("интерфейс готов");
            app.status = "Запускаю профиль…".into();
            app.progress = 0;
        }
        if !setup && start.is_none() {
            if mode == "/accept" {
                app.accept_hotkey(offer_signal);
            } else if mode == "/monitor" {
                app.background(None);
            } else if mode == "/menu" || mode == "/resume" {
                PostMessageW(h, SIGNAL, if mode == "/menu" { 6 } else { 7 }, 0);
            } else if mode == "/updated" {
                app.status = format!("happy zapret обновлён до v{VERSION}");
                app.progress = 100;
            } else if mode == "/trayscan" {
                app.act(h, "scan")?;
            } else if mode == "/traycheck" {
                app.launch("check")
            }
        }

        PostMessageW(h, WM_TIMER, 1, 0);
        let mut msg = MSG::default();
        let mut idle = 0;
        let mut resume_requested = false;
        let mut slider = None;
        let mut drag = Drag::default();
        let mut toast_press = None;
        let mut main_press: Option<Target> = None;
        let mut keyboard = Keyboard::default();
        let mut pointer = None;
        loop {
            let status = GetMessageW(&mut msg, null_mut(), 0, 0);
            if status < 0 {
                return Err(std::io::Error::last_os_error())
                    .context("Ошибка очереди сообщений Windows");
            }
            if status == 0 {
                break;
            }
            let is_pop = msg.hwnd == popup.0;

            let mut id = String::new();
            match msg.message {
                tray_popup::DONE if msg.hwnd == h => {
                    // Ignore foreign/spurious wakeups. The result is never a message parameter.
                    if !tray_menu.as_ref().is_some_and(tray_popup::Popup::finished) {
                        continue;
                    }
                }
                #[cfg(feature = "motion-preview")]
                WM_RBUTTONUP if MOTION_PREVIEW && msg.hwnd == h => {
                    PostMessageW(h, SIGNAL, 6, 0);
                    continue;
                }
                #[cfg(feature = "motion-preview")]
                preview_icon::RESTORE if MOTION_PREVIEW && msg.hwnd == h => {
                    if let Some(icon) = &_preview_icon {
                        icon.restore();
                    }
                    continue;
                }
                CLEAR_FOCUS if msg.hwnd == h => {
                    if main_press.take().is_some() && GetCapture() == h {
                        ReleaseCapture();
                    }
                    if !keyboard.clear() && main_canvas.as_ref().is_none_or(|c| c.hot.is_empty()) {
                        continue;
                    }
                    if let Some(canvas) = main_canvas.as_mut() {
                        canvas.hot.clear();
                    }
                }
                REFIT_DISPLAY if msg.hwnd == h || is_pop => {
                    if is_pop {
                        toast_canvas = None;
                        last_toast = None;
                        toast_opaque = false;
                    } else {
                        #[cfg(feature = "terminal")]
                        app.terminal.stop_motion();
                        main_canvas = None;
                        painted_second = None;
                    }
                }
                WM_TIMER if msg.hwnd == h && msg.wParam == 1 => {
                    if app.work.is_none() && start.take().is_some() {
                        if pause_state() == 0 {
                            app.launch_with_proxy("startup", app.tg_start)
                        } else {
                            app.toast = false;
                        }
                    } else if let Some(t) = tray_pending {
                        if !tray().is_null() {
                            tray_pending = None;
                            app.configure_tray()?;
                        } else if t.elapsed() >= ms(3000) {
                            tray_pending = None;
                            support::event("трей не запустился за 3 с");
                            if app.search.enabled {
                                app.configure_tray()?;
                            }
                            log(
                                home().join("watch.log"),
                                "Трей не готов · проверьте мониторинг",
                            );
                        }
                    }
                    #[cfg(feature = "terminal")]
                    let waiting = (
                        app.lookup.is_some(),
                        app.probing.is_some(),
                        app.terminal.zap_check.is_some(),
                        app.terminal.tg_check.is_some(),
                    );
                    // A release lookup may finish after the window disappears.
                    // Keep the offer for later without installing over a game.
                    if !app.visible || IsIconic(h) != 0 {
                        app.auto_pending = false;
                    }
                    #[cfg(feature = "motion-preview")]
                    if MOTION_PREVIEW {
                        app.tick_preview(Instant::now());
                    }
                    app.poll();
                    #[cfg(feature = "terminal")]
                    {
                        if app.terminal.expire() {
                            app.revision = app.revision.wrapping_add(1);
                        }
                        app.terminal.poll();
                        app.poll_service();
                        if waiting
                            != (
                                app.lookup.is_some(),
                                app.probing.is_some(),
                                app.terminal.zap_check.is_some(),
                                app.terminal.tg_check.is_some(),
                            )
                        {
                            app.revision = app.revision.wrapping_add(1);
                        }
                    }
                    if app.work.is_none() {
                        if let Some(ticket) = app.accept_queued.take() {
                            app.background(Some(ticket));
                        }
                    }
                    if resume_requested && app.work.is_none() {
                        resume_requested = false;
                        app.launch("resume");
                    }
                    let minimized = app.visible && IsIconic(h) != 0;
                    // Re-align with the animation timeline instead of accumulating timer drift.
                    let delay = if app.toast
                        && app.look.motion
                        && (app.appeared.elapsed() < ms(250)
                            || app.until.is_some_and(|e| {
                                e.saturating_duration_since(Instant::now()) < ms(300)
                            })) {
                        32
                    } else if terminal
                        && app.look.animate_art
                        && app.look.art == 1
                        && (app.toast
                            || (app.visible
                                && !minimized
                                && matches!(app.page, Main | Compact | Settings | Setup)))
                    {
                        let t = animation_start.elapsed().as_millis();
                        ((t * 12 / 1000 + 1) * 1000).div_ceil(12) - t
                    } else {
                        100 - animation_start.elapsed().as_millis() % 100
                    };
                    #[cfg(feature = "terminal")]
                    let delay = if app.terminal.enabled
                        && app.visible
                        && !app.toast
                        && !growing
                        && app.work.is_none()
                        && start.is_none()
                        && app.accept_queued.is_none()
                        && !waiting.0
                        && !waiting.1
                        && !waiting.2
                        && !waiting.3
                        && app.terminal.pending.is_none()
                        && app.terminal.controls.loading.is_none()
                        && app.terminal.pulse().is_none()
                        && !(matches!(app.page, Main | Compact) && app.reveal_step() < BAR_STEPS)
                        && (!matches!(app.page, Main | Compact | Settings | Setup)
                            || app.look.art >= 2
                            || (!app.look.animate_art && !app.terminal.zoom)
                            || app.terminal.still.is_some()
                            || app.terminal.message.is_some())
                    {
                        let now = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default();
                        (1000 - now.as_millis() % 1000).min(500)
                    } else {
                        delay
                    };
                    #[cfg(feature = "terminal")]
                    let delay = if app.terminal.enabled
                        && app.visible
                        && !minimized
                        && matches!(app.page, Main | Compact)
                        && growing
                        && app.reveal_step() < BAR_STEPS
                    {
                        delay.min(BAR_DURATION_MS / BAR_STEPS as u128)
                    } else {
                        delay
                    };
                    #[cfg(feature = "terminal")]
                    let delay = if app.visible
                        && !minimized
                        && app.look.motion
                        && (app.terminal.flight.is_some() || app.terminal.pulse().is_some())
                    {
                        delay.min(MOTION_TICK)
                    } else {
                        delay
                    };
                    let delay = if start.is_none()
                        && tray_pending.is_none()
                        && !resume_requested
                        && app.idle_minimized(minimized)
                    {
                        1000
                    } else {
                        delay
                    };
                    #[cfg(feature = "terminal")]
                    let delay = app.effects_delay(delay, minimized);
                    #[cfg(feature = "motion-preview")]
                    let delay = if MOTION_PREVIEW && app.preview_playing() {
                        delay.min(32)
                    } else {
                        delay
                    };
                    SetTimer(h, 1, delay.max(10) as u32, None);
                    #[cfg(feature = "terminal")]
                    let checking_version = app.terminal.controls.signalled_zap
                        || app.terminal.controls.signalled_tg
                        || app.terminal.zap_check.is_some()
                        || app.terminal.tg_check.is_some();
                    #[cfg(not(feature = "terminal"))]
                    let checking_version = false;
                    if !checking_version
                        && tray_menu.is_none()
                        && !app.visible
                        && !app.toast
                        && app.work.is_none()
                        && start.is_none()
                        && app.lookup.is_none()
                        && app.login.proxy.is_none()
                        && tray_pending.is_none()
                    {
                        idle += 1;
                        if idle >= 20 {
                            break;
                        }
                    } else {
                        idle = 0
                    }
                }
                #[cfg(feature = "terminal")]
                0x02a3 if msg.hwnd == h => {
                    // WM_MOUSELEAVE
                    if keyboard.active() {
                        continue;
                    }
                    if let Some(canvas) = main_canvas.as_mut() {
                        canvas.hot.clear();
                    }
                }
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP if msg.hwnd == h || is_pop => {
                    #[cfg(feature = "terminal")]
                    if !is_pop && msg.message == WM_MOUSEMOVE {
                        let mut t = TRACKMOUSEEVENT::default();
                        t.cbSize = size_of_val(&t) as u32;
                        t.hwndTrack = h;
                        t.dwFlags = TME_LEAVE;
                        TrackMouseEvent(&mut t);
                    }
                    if drag.handle(h, &msg) {
                        continue;
                    }
                    let Some(canvas) = (if is_pop {
                        toast_canvas.as_mut()
                    } else {
                        main_canvas.as_mut()
                    }) else {
                        continue;
                    };
                    let x = msg.lParam as i16 as i32;
                    let y = (msg.lParam >> 16) as i16 as i32;
                    let hit = canvas.hit(x, y);
                    let position = (msg.pt.x, msg.pt.y);
                    let moved = !is_pop && pointer.replace(position) != Some(position);
                    if !is_pop && msg.message == WM_MOUSEMOVE && !moved && keyboard.active() {
                        continue;
                    }
                    let lost_focus = !is_pop && keyboard.clear();
                    if !is_pop
                        && msg.message == WM_LBUTTONDOWN
                        && matches!(hit.as_str(), "trans" | "strength")
                    {
                        SetCapture(h);
                        slider = Some(hit == "strength");
                    }
                    if let Some(strength) = slider {
                        let captured = GetCapture() == h;
                        let before = (app.look.blur, app.look.opacity);
                        if captured && app.page == Settings {
                            if strength {
                                app.look.blur = canvas.slider(x, 100) as usize
                            } else {
                                app.look.opacity = 100 - canvas.slider(x, 95)
                            }
                        }
                        if captured
                            && msg.message == WM_MOUSEMOVE
                            && msg.wParam & 1 != 0
                            && !lost_focus
                            && before == (app.look.blur, app.look.opacity)
                        {
                            continue;
                        }
                        if !captured || msg.message == WM_LBUTTONUP || msg.wParam & 1 == 0 {
                            slider = None;
                            if captured {
                                ReleaseCapture();
                            }
                            if let Err(e) = app.look.save() {
                                alert(&e.to_string());
                            }
                        }
                        canvas.hot.clear();
                    } else {
                        let hand = !hit.is_empty() && !app.action_blocked(&hit);
                        SetCursor(LoadCursorW(
                            null_mut(),
                            if hand { IDC_HAND } else { IDC_ARROW },
                        ));
                        if msg.message == WM_LBUTTONDOWN && hit.is_empty() && !is_pop {
                            drag.begin(h, msg.pt);
                            canvas.hot.clear();
                            if !lost_focus {
                                continue;
                            }
                        }
                        if msg.message == WM_LBUTTONDOWN {
                            if is_pop {
                                toast_press = Some(hit.clone());
                            } else if hand {
                                SetCapture(h);
                                main_press = Target::at(canvas, page, x, y);
                            }
                        }
                        if msg.message == WM_LBUTTONUP {
                            let activate = if is_pop {
                                toast_press.take().as_ref() == Some(&hit)
                            } else if let Some(press) = main_press.take() {
                                let captured = GetCapture() == h;
                                if captured {
                                    ReleaseCapture();
                                }
                                press.release(canvas, page, x, y, captured)
                            } else {
                                false
                            };
                            if activate {
                                id = hit.clone();
                            }
                        }
                        if id.is_empty() && canvas.hot == hit && !lost_focus {
                            continue;
                        }
                        canvas.hot = hit;
                    }
                }
                WM_MOUSEWHEEL if msg.hwnd == h => {
                    let max = match page {
                        Table => app.rows.len().saturating_sub(PROFILE_ROWS),
                        Folders => app.dirs.len().saturating_sub(8),
                        _ => continue,
                    };
                    keyboard.clear();
                    if let Some(canvas) = main_canvas.as_mut() {
                        canvas.hot.clear();
                    }
                    app.offset = if (msg.wParam >> 16) as i16 > 0 {
                        app.offset.saturating_sub(1)
                    } else {
                        (app.offset + 1).min(max)
                    }
                }
                WM_KEYDOWN if msg.hwnd == h && msg.wParam == VK_ESCAPE as usize => {
                    if msg.lParam & (1 << 30) != 0 {
                        continue;
                    }
                    if main_press.take().is_some() && GetCapture() == h {
                        ReleaseCapture();
                        continue;
                    }
                    id = "close".into()
                }
                WM_KEYDOWN
                    if msg.hwnd == h
                        && page == Updates
                        && msg.wParam == 86
                        && GetKeyState(VK_CONTROL as i32) < 0 =>
                {
                    id = "paste".into()
                }
                WM_KEYDOWN
                    if msg.hwnd == h
                        && app.visible
                        && IsIconic(h) == 0
                        && GetCapture() != h
                        && GetKeyState(VK_CONTROL as i32) >= 0
                        && GetKeyState(VK_MENU as i32) >= 0
                        && matches!(
                            msg.wParam as u16,
                            VK_TAB | VK_RETURN | VK_SPACE | VK_LEFT | VK_RIGHT
                        ) =>
                {
                    let Some(canvas) = main_canvas.as_mut() else {
                        continue;
                    };
                    let key = msg.wParam as u16;
                    if key == VK_TAB {
                        pointer = Some((msg.pt.x, msg.pt.y));
                        keyboard.advance(&app, canvas, GetKeyState(VK_SHIFT as i32) < 0);
                    } else if let Some(action) =
                        keyboard.action(&app, canvas, key, msg.lParam & (1 << 30) != 0)
                    {
                        id = action;
                    } else {
                        continue;
                    }
                }
                SIGNAL => {
                    if MOTION_PREVIEW && msg.wParam == 5 && !is_pop {
                        // WM_CLOSE / Alt+F4 ends the standalone demo on any screen.
                        break;
                    }
                    if offline
                        && !matches!(msg.wParam, 1 | 5)
                        && !(MOTION_PREVIEW && msg.wParam == 6)
                    {
                        continue;
                    }
                    if matches!(msg.wParam, 10 | 11) {
                        if !app.setup && app.login.started.is_none() && pause_state() == 0 {
                            app.login.started = Some(Instant::now());
                            if app.work.is_none() {
                                app.launch_with_proxy("startup", app.tg_start);
                            } else if !matches!(
                                app.job.as_str(),
                                "startup"
                                    | "check"
                                    | "connected"
                                    | "scan"
                                    | "quick"
                                    | "accept"
                                    | "pause5"
                                    | "pause15"
                                    | "pause30"
                                    | "pause99"
                            ) {
                                start = Some(Instant::now());
                            }
                        }
                        if msg.wParam == 11 {
                            id = "open".into();
                        }
                    } else if matches!(msg.wParam, 8 | 9) {
                        if start.is_none() {
                            if msg.wParam == 9 {
                                app.accept_hotkey(msg.lParam);
                            } else {
                                app.background(None);
                            }
                        }
                    } else if msg.wParam == 6 {
                        if let Some(menu) = &tray_menu {
                            menu.cancel();
                        } else {
                            match tray_popup::Popup::open(h, &mut app) {
                                Ok(menu) => tray_menu = Some(menu),
                                Err(e) => app.inform(
                                    "меню недоступно",
                                    "не удалось открыть меню",
                                    &e.to_string(),
                                    3500,
                                ),
                            }
                        }
                    } else if msg.wParam == 7 && app.work.is_some() {
                        resume_requested = true;
                    } else {
                        id = match msg.wParam {
                            7 => "resume",
                            2 => "check",
                            3 => "scan",
                            4 => "exit",
                            5 => {
                                if is_pop {
                                    "dismiss"
                                } else {
                                    "close"
                                }
                            }
                            _ => "open",
                        }
                        .into()
                    }
                }
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    continue;
                }
            }
            if id.is_empty() && tray_menu.as_ref().is_some_and(tray_popup::Popup::finished) {
                if let Some(menu) = tray_menu.take() {
                    match menu.finish() {
                        Ok((snapshot, command)) => id = app.finish_tray_menu(h, snapshot, command),
                        Err(e) => app.inform(
                            "меню недоступно",
                            "не удалось открыть меню",
                            &e.to_string(),
                            3500,
                        ),
                    }
                }
            }
            if !id.is_empty() {
                if matches!(
                    id.as_str(),
                    "check"
                        | "start-check"
                        | "offer-apply"
                        | "scan"
                        | "connected"
                        | "quick"
                        | "restart"
                        | "resume"
                        | "proxyrestart"
                ) || id.starts_with("pause")
                    || profile_id(&id)
                {
                    start = None
                }
                #[cfg(feature = "terminal")]
                if app.terminal.enabled {
                    SetTimer(h, 1, 25, None);
                }
                #[cfg(feature = "terminal")]
                let before = (app.view_key(), app.choice(&id));
                match app.act(h, &id) {
                    Ok(true) => break,
                    #[cfg(feature = "terminal")]
                    Ok(false) => app.feedback(before.0, before.1, &id),
                    Err(e) => {
                        #[cfg(feature = "terminal")]
                        if app.terminal.enabled {
                            app.terminal.show_error(format!("{e:#}"));
                            app.visible = true;
                        } else {
                            alert(&e.to_string())
                        }
                        #[cfg(not(feature = "terminal"))]
                        {
                            app.status = e.to_string();
                            alert(&app.status)
                        }
                    }
                    #[cfg(not(feature = "terminal"))]
                    Ok(false) => {}
                }
            }
            let drawable = app.visible && IsIconic(h) == 0;
            #[cfg(feature = "terminal")]
            if terminal {
                app.tick_meter(Instant::now());
            }
            #[cfg(feature = "terminal")]
            if !drawable || !app.look.motion || app.terminal.message.is_some() {
                app.terminal.stop_motion();
            }
            let main_open = !app.setup && drawable;
            if !offline
                && main_open
                && start.is_none()
                && app.job != "startup"
                && !was_open
                && matches!(app.page, Main | Compact | Updates)
            {
                #[cfg(feature = "terminal")]
                if terminal && app.login.started.is_none() && app.work.is_none() {
                    if let Err(e) = app.check_components(app.update_choices()) {
                        log(
                            home().join("watch.log"),
                            &format!("Проверка обновлений · {e:#}"),
                        );
                    }
                }
                if !terminal && app.auto_update && app.lookup.is_none() {
                    app.auto_pending = true;
                    app.lookup = Some(thread::spawn(latest_app_tag));
                }
                was_open = true;
            }
            if app.toast || (drawable && matches!(app.page, Main | Compact | Setup | Settings)) {
                app.art_time = animation_start.elapsed().as_secs_f64();
                app.frame = if app.look.animate_art {
                    app.art
                        .as_ref()
                        .map_or(0, |art| art.frame(animation_start.elapsed()))
                } else {
                    0
                };
            }

            let blur = app.blur_strength();
            if app.look.background == Background::Black && toast_surface.release_on_black(popup.0) {
                last_toast = None;
                toast_press = None;
            }
            if app.visible {
                if drawable {
                    if app.look.background == Background::Black
                        && (main_surface.has_backdrop() || !main_surface.available())
                    {
                        main_surface.release_on_black(h);
                    }
                    let surface = main_surface.target(&composition, h, blur, 255);
                    app.can_blur = main_surface.available();
                    minimized_since = None;
                    let stamp = clock();
                    let elapsed = app.timer.seconds();
                    let samples = (app.reveal, app.expected_samples());
                    // The button may stay in exactly the same place while
                    // its candidate changes between mouse-down and release.
                    #[cfg(feature = "terminal")]
                    if painted_offer != app.terminal.controls.offer {
                        if main_press.as_ref().is_some_and(Target::is_offer) {
                            main_press = None;
                            if GetCapture() == h {
                                ReleaseCapture();
                            }
                        }
                        keyboard.clear_offer();
                        painted_offer.clone_from(&app.terminal.controls.offer);
                        painted = None;
                    }
                    let key = (
                        app.page,
                        app.look.background,
                        app.revision,
                        app.work.is_some(),
                        app.release.is_some(),
                    );
                    let partial = (terminal
                        || matches!(app.page, Main | Compact | Setup | Settings))
                        && msg.message == WM_TIMER
                        && msg.hwnd == h
                        && msg.wParam == 1
                        && painted == Some(key)
                        && painted_second.is_some()
                        && main_canvas.is_some()
                        && page == app.page;
                    let c = app.page.canvas(h, &mut page, &mut main_canvas)?;
                    #[cfg(feature = "terminal")]
                    let effects = (
                        app.reveal_step(),
                        app.art_index(),
                        app.terminal.pulse(),
                        app.motion_frame(),
                    );
                    #[cfg(feature = "terminal")]
                    let terminal_patch = painted_effects.filter(|_| {
                        app.terminal.enabled
                            && partial
                            && painted_report == Some(app.report_id)
                            && painted_samples == Some(samples)
                            && painted_elapsed.is_some() == elapsed.is_some()
                    });
                    #[cfg(not(feature = "terminal"))]
                    let terminal_patch = None::<()>;
                    if let Some(_previous_effects) = terminal_patch {
                        #[cfg(feature = "terminal")]
                        {
                            let (bars, frame, pulse, flight) = _previous_effects;
                            if painted_meter != Some(app.meter_value()) {
                                if let Some(area) = app.meter_area(page) {
                                    app.paint_meter(c, page);
                                    c.show_art(surface, app.alpha(), area);
                                }
                            }
                            if app.has_clock(page) && painted_second.as_ref() != Some(&stamp) {
                                App::draw_clock(c, &stamp);
                                c.show_art(surface, app.alpha(), (277, 16, 104, 28));
                            }
                            if app.terminal.message.is_none() {
                                let prompt = effects.3.and_then(FlightFrame::prompt);
                                if Option::and_then(flight, FlightFrame::prompt) != prompt {
                                    let area = FlightFrame::draw_prompt(c, prompt);
                                    c.show_art(surface, app.alpha(), area);
                                }
                                if flight != effects.3 {
                                    if let Some(mark) = effects.3.or(flight) {
                                        let area = mark.draw(c, effects.3.is_none());
                                        keyboard.draw(&app, c, Some(area));
                                        c.show_art(surface, app.alpha(), area);
                                    }
                                }
                                if pulse != effects.2 {
                                    if let Some(area) = app.patch_option(c, page) {
                                        // Adjacent options share a repainted strip.
                                        keyboard.draw(&app, c, Some(area));
                                        c.show_art(surface, app.alpha(), area);
                                    }
                                }
                                if let Some(seconds) = elapsed.filter(|_| {
                                    matches!(page, Main | Compact)
                                        && !app.terminal.zoom
                                        && painted_elapsed != elapsed
                                        && app.terminal.pending.is_none()
                                }) {
                                    let (right, y) = if page == Compact {
                                        (412, 225)
                                    } else if app.progress_visible() {
                                        (878, 396)
                                    } else {
                                        (486, 396)
                                    };
                                    App::terminal_timer(c, right, y, seconds);
                                    c.show_art(surface, app.alpha(), (right - 82, y, 82, 24));
                                }
                                if matches!(page, Main | Compact)
                                    && !app.terminal.zoom
                                    && bars != effects.0
                                {
                                    let area = App::quality_bar(
                                        c,
                                        page == Compact,
                                        ProfileStats::new(&app.data).quality(),
                                        effects.0,
                                    );
                                    c.show_art(surface, app.alpha(), area);
                                    if page == Main {
                                        app.terminal_bars(c, false, effects.0);
                                        c.show_art(surface, app.alpha(), (54, 330, 803, 28));
                                    }
                                }
                                if matches!(page, Main | Compact | Settings | Setup)
                                    && frame != effects.1
                                {
                                    if let Some(area) = app.terminal_animation(c, page) {
                                        c.show_art(surface, app.alpha(), area);
                                        if app.terminal.zoom && page != Compact {
                                            app.frame_counter(c);
                                            c.show_art(surface, app.alpha(), (36, 565, 160, 24));
                                        }
                                    }
                                }
                            }
                        }
                    } else if partial && !terminal {
                        let report_changed = painted_report != Some(app.report_id);
                        let samples_changed = painted_samples != Some(samples);
                        if report_changed && matches!(page, Main | Compact | Setup) {
                            app.refresh_report(c, page, samples_changed, |c, area| {
                                c.show_art(surface, app.alpha(), area);
                            });
                        }
                        if app.look.animate_art
                            && (page != Main || app.release.is_none())
                            && matches!(app.look.art, 0 | 1)
                        {
                            let area = app.refresh_art(c, page);
                            c.show_art(surface, app.alpha(), area);
                        }
                        if app.look.motion {
                            if app.work.is_some() && matches!(page, Main | Compact | Setup) {
                                let area = app.refresh_logo(c, page);
                                c.show_art(surface, app.alpha(), area);
                            }
                            if growing && page == Main && !samples_changed {
                                for i in 0..3 {
                                    app.bars(c, i, false);
                                    c.show_art(
                                        surface,
                                        app.alpha(),
                                        (182 + 292 * i as i32, 293, 112, 44),
                                    );
                                }
                            }
                        }
                        if page == Main && !report_changed && painted_elapsed != elapsed {
                            c.fill(735, 454, 94, 25, 0);
                            app.timer.draw(c);
                            c.show_art(surface, app.alpha(), (735, 454, 94, 25));
                        }
                        if page == Main && painted_second.as_ref() != Some(&stamp) {
                            c.fill(438, 70, 96, 24, 0);
                            c.t(440, 72, 92, 14, &stamp[6..]);
                            c.show_art(surface, app.alpha(), (438, 70, 96, 24));
                        }
                    } else {
                        app.render(c, page);
                        #[cfg(feature = "terminal")]
                        if let Some(mark) = effects.3 {
                            mark.draw(c, false);
                            if let Some(prompt) = mark.prompt() {
                                FlightFrame::draw_prompt(c, Some(prompt));
                            }
                        }
                        keyboard.draw(&app, c, None);
                        c.show(surface, app.alpha(), 255);
                    }
                    growing = app.reveal.elapsed() < ms(500);
                    #[cfg(feature = "terminal")]
                    if app.terminal.enabled {
                        growing = app.look.motion
                            && ((matches!(page, Main | Compact) && effects.0 < BAR_STEPS)
                                || effects.2.is_some()
                                || effects.3.is_some());
                        painted_effects = Some(effects);
                        painted_meter = Some(app.meter_value());
                    }
                    painted = Some(key);
                    painted_report = Some(app.report_id);
                    painted_samples = Some(samples);
                    painted_elapsed = elapsed;
                    painted_second = Some(stamp);
                } else {
                    painted_second = None;
                    if minimized_since.get_or_insert_with(Instant::now).elapsed() >= ms(5000) {
                        main_canvas = None;
                    }
                }
                if IsWindowVisible(h) == 0 {
                    ShowWindow(h, SW_SHOW);
                    SetForegroundWindow(h);
                }
            } else if IsWindowVisible(h) != 0 {
                painted_second = None;
                main_canvas = None;
                main_press = None;
                keyboard.clear();
                ShowWindow(h, SW_HIDE);
            }
            if app.toast {
                if toast_canvas.is_none() {
                    let (w, h) = Toast.size();
                    let c = Canvas::for_window(popup.0, w, h)?;
                    c.place(popup.0, true);
                    toast_canvas = Some(c);
                }
                let mini = toast_canvas
                    .as_mut()
                    .context("Не удалось подготовить уведомление")?;

                if !shown {
                    #[cfg(feature = "terminal")]
                    {
                        app.terminal.toast_fx.page = 0;
                    }
                    app.appeared = Instant::now();
                    shown = true;
                }
                #[cfg(feature = "terminal")]
                let (phase, toast_accent) = (app.toast_phase(Instant::now()), app.terminal.color);
                #[cfg(feature = "terminal")]
                {
                    app.terminal.toast_fx.frame = phase;
                }
                #[cfg(not(feature = "terminal"))]
                let (phase, toast_accent) = (0_u8, 0_u32);
                let fade = app.toast_opacity(Instant::now());
                let previous = popup.0;
                let surface = toast_surface.target(&composition, &mut popup.0, mini, blur, fade)?;
                let pop = popup.0;
                let toast_alpha = toast_surface.alpha(app.alpha(), blur);
                if pop != previous {
                    // A fresh layered window needs a full frame, even at steady opacity.
                    last_toast = None;
                    toast_press = None;
                }
                let key = (
                    app.report_id,
                    app.revision,
                    (app.progress, phase, toast_accent),
                    app.work.is_some(),
                    app.fresh_measurement,
                    app.proxy_fresh,
                    toast_alpha,
                    app.look.background,
                    app.look.art,
                    app.look.motion,
                    app.look.animate_art,
                    app.timer.seconds(),
                );
                // Monitoring notifications have a different layout. Only their animation
                // can be updated in place while the same message is on screen.
                let notice = app.notice.as_ref().map(|_| app.revision);
                let steady = fade == 255
                    && toast_opaque
                    && msg.message == WM_TIMER
                    && last_toast.is_some()
                    && painted_notice == notice;
                if terminal && steady && last_toast == Some(key) {
                    #[cfg(feature = "terminal")]
                    if notice.is_none() && painted_toast_meter != Some(app.meter_value()) {
                        app.paint_meter(mini, Toast);
                        mini.show_art(surface, toast_alpha, TOAST_BAR);
                    }
                    #[cfg(feature = "terminal")]
                    if toast_frame != Some(app.art_index()) {
                        if let Some(region) = app.terminal_animation(mini, Toast) {
                            mini.show_art(surface, toast_alpha, region);
                        }
                    }
                } else if !terminal && steady {
                    if notice.is_none() && last_toast != Some(key) {
                        app.refresh_report(mini, Toast, false, |c, area| {
                            c.show_art(surface, toast_alpha, area);
                        });
                    }
                    if app.look.animate_art && matches!(app.look.art, 0 | 1) {
                        let region = app.refresh_art(mini, Toast);
                        mini.show_art(surface, toast_alpha, region);
                    }
                } else {
                    app.render(mini, Toast);
                    mini.show(surface, toast_alpha, fade);
                }
                #[cfg(feature = "terminal")]
                {
                    toast_frame = Some(app.art_index());
                    painted_toast_meter = Some(app.meter_value());
                }
                painted_notice = notice;
                toast_opaque = fade == 255;
                last_toast = Some(key);
                if IsWindowVisible(pop) == 0 {
                    let before = GetForegroundWindow();
                    let displayed = show_toast(pop);
                    let after = GetForegroundWindow();
                    support::toast(displayed, after == pop || after == h, before != after);
                    if displayed && app.job == "startup" {
                        app.login.mark("окно уведомления показано");
                    }
                }
            } else if IsWindowVisible(popup.0) != 0 {
                toast_surface.dismiss();
                last_toast = None;
                shown = false;
                toast_canvas = None;
                toast_press = None;
                SetWindowPos(
                    popup.0,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW,
                );
            }
        }
        if let Some(menu) = tray_menu.take() {
            menu.cancel();
            let _ = menu.finish();
        }
        drop(toast_surface);
        drop(main_surface);
        Ok(())
    }
}

#[test]
fn animation_timing() {
    let art = Art::load();
    for t in [
        0, 20, 50, 99, 100, 101, 110, 220, 220, 390, 400, 799, 800, 860, 35711,
    ] {
        assert_eq!(art.frame(ms(t)), (t / 100 % 8) as usize)
    }
}
#[test]
fn toast_lifetime() {
    let mut app = App::new(false);
    app.toast = true;
    app.work = Some(thread::spawn(|| Ok(())));
    while app.work.is_some() {
        app.poll();
        thread::yield_now();
    }
    assert!(app.toast);
    let remain = app.until.unwrap().saturating_duration_since(Instant::now());
    assert!(remain > ms(1800) && remain <= ms(2000));
    app.until = Some(Instant::now());
    app.poll();
    assert!(!app.toast);
}
#[test]
fn previews() {
    let mut a = App::new(true);
    a.auto_update = false;
    a.table();
    a.data = parse("ALT13|5|106,88,93,128,96|195,120,183,182,133|68,72,68,67,75|223|112");
    a.alt = "ALT13".into();
    if let Some((name, data)) = a.rows.iter().find(|(name, _)| name == "ALT5") {
        a.alt = name.clone();
        a.data = data.clone();
    }
    // Demo history is isolated from the installed profile and persisted queue.
    a.pool = Pool::example();
    a.rows.retain(|(n, _)| !a.pool.contains(n));
    let bad = parse("ALT8|2|-1,-1|-1,-1|-1,-1|-1|-1|-1|-1|-1|-1|-1|-1|-1");
    let at = 8.min(a.rows.len());
    a.rows.splice(
        at..at,
        [
            ("ALT8".into(), bad.clone()),
            ("SIMPLE FAKE ALT".into(), Series::default()),
            ("FAKE TLS AUTO ALT".into(), bad),
        ],
    );
    a.profile.alt = format!("general ({})", a.alt);
    a.history_stamp = "последнее сравнение   /   24.12 16:04:51".into();
    a.choice = r"C:\Program Files\happy zapret\zapret".into();
    a.look = Look::default();
    a.art_time = 0.45;
    a.when = clock();
    a.frame = 1;
    a.reveal = Instant::now() - ms(800);
    a.fresh_measurement = true;
    a.progress = 100;
    a.timer = CheckTimer::Done(68);
    a.tg_status = "Порт 1443 открыт  ·  внешних TCP: 16".into();
    a.tg_version = "v1.12.0 / актуально".into();
    for (page, name) in [
        (Main, "preview"),
        (Settings, "settings"),
        (Compact, "compact"),
        (Setup, "installer"),
        (Toast, "notification"),
        (Updates, "update"),
        (Table, "compare"),
        (Details, "details"),
        (Diag, "diagnostics"),
        (Folders, "folders"),
    ] {
        a.progress = if page == Setup { 0 } else { 100 };
        a.status = match page {
            Setup => "Активный профиль продолжит работать.".into(),
            Updates => "Проверить наличие новой версии на GitHub".into(),
            _ => format!("{} · {}", a.alt, grade(&a.data)),
        };
        let (x, y) = page.size();
        let mut c = Canvas::new(x, y);
        a.render(&mut c, page);
        assert!(!c.hits.is_empty());
        c.snap(name);
        if page == Table && a.rows.len() > PROFILE_ROWS {
            a.offset = PROFILE_ROWS;
            a.render(&mut c, page);
            c.snap("compare2");
            a.offset = 0;
        }
        if page == Main {
            a.look.art = 0;
            a.art = Some(Art::load());
            for frame in 0..8 {
                a.frame = frame;
                a.render(&mut c, page);
                c.snap(&format!("pursuer{frame}"));
            }
            for step in 0..60 {
                a.look.art = 1;
                a.art_time = step as f64 / 10.;
                a.render(&mut c, page);
                c.snap(&format!("starframe{step}"));
            }
            let orig = a.art.take();
            a.art = Some(Art::mask());
            a.look.art = 2;
            a.frame = 0;
            a.render(&mut c, page);
            c.snap("mask");
            a.art = orig;
            a.frame = 1;
            a.look.art = 1;
        }
        if matches!(page, Main | Compact | Toast | Settings) {
            a.look.art = 1;
            a.art_time = 0.45;
            a.render(&mut c, page);
            c.snap(&format!("stars-{name}"));
            a.look.art = 1;
        }
        if page == Main {
            a.release = Some("v2.6.0".into());
            a.render(&mut c, page);
            c.snap("notice");
            assert_eq!(c.hits.iter().filter(|x| x.1 == "self").count(), 1);
            assert_eq!(c.hits.iter().filter(|x| x.1 == "later").count(), 1);
            let mut u = Canvas::new(Updates.size().0, Updates.size().1);
            a.render(&mut u, Updates);
            assert!(u.hits.iter().any(|x| x.1 == "self"));
            a.release = None;
        }
    }
}
#[test]
#[ignore]
fn live() -> Result<()> {
    let mut p = Profile::load()?;
    p.detect()?;
    println!("{} {} {}", sid()?, p.root.display(), p.alt);
    let pid = active(&p.root)?.context("Нет процесса")?;
    println!("title {}", title(pid));
    println!("{:?}", measure(&p.alt, 5, 0, 85)?);
    println!("{:?} {:?} {:?}", latest(), tg_release(), latest_app_tag());
    Ok(())
}

#[test]
fn stars_inside_corners() {
    let mut a = App::new(false);
    a.look.art = 1;
    a.look.motion = true;
    let mut c = Canvas::scaled(912, 608, 1.);
    for i in 0..80 {
        c.start();
        a.art_time = i as f64 / 10.;
        a.main_art(&mut c);
        assert!(c.inside(616, 66, 880, 236));
    }
}

fn bar_height(v: i32, max: i32) -> i32 {
    if v <= 0 {
        0
    } else {
        let max = i64::from(max).max(1);
        ((i64::from(v) * 44 + max / 2) / max).clamp(1, 44) as i32
    }
}
#[test]
fn malformed_profile_titles_can_still_be_rendered() {
    let mut app = App::new(true);
    let mut canvas = Canvas::scaled(340, 144, 1.);
    for title in ["", " ALT123456789012", "Профиль ALT42"] {
        app.alt = title.into();
        canvas.start();
        app.profile_title(&mut canvas, 5, 5, 290, 65);
    }
}

#[test]
fn shared_scale() {
    let mut a = App::new(true);
    let mut c = Canvas::new(912, 608);
    for n in [0, 3, 5, 10] {
        for series in &mut a.data[..3] {
            *series = vec![120; n]
        }
        a.render(&mut c, Main);
        assert_eq!(
            c.hits
                .iter()
                .filter(|(_, key)| key.starts_with("bar"))
                .count(),
            3 * n
        );
    }
    assert_eq!(bar_height(200, 500), 18);
    assert_eq!(bar_height(120, 120), 44);
    assert_eq!(bar_height(i32::MAX, i32::MAX), 44);
    assert_eq!(bar_height(i32::MAX / 2, i32::MAX), 22);
    assert_eq!(bar_height(-1, 500), 0);
}

#[test]
fn no_auto_update_when_disabled_or_hidden() {
    let mut a = App::new(false);
    for (enabled, visible) in [(false, true), (true, false)] {
        a.auto_pending = true;
        a.auto_update = enabled;
        a.visible = visible;
        a.release = Some("v99.1".into());
        a.poll();
        assert!(a.work.is_none());
        assert!(!a.auto_pending);
    }
}

#[test]
fn newest_detailed_measurement_wins_and_old_single_samples_do_not_override_it() -> Result<()> {
    let dir = env::temp_dir().join(format!("hz-measurements-{}", stamp()));
    fs::create_dir(&dir)?;
    let now = SystemTime::now();
    let put = |name: &str, data: &str, seconds| -> Result<()> {
        let path = dir.join(name);
        fs::write(&path, data)?;
        fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .set_modified(now - Duration::from_secs(seconds))?;
        Ok(())
    };
    let mut a = App::new(true);
    a.profile.alt = "general (ALT7)".into();
    let restore = |a: &mut App| {
        a.restore_measurement(App::measurement_files(&dir, &dir).into_iter().map(read));
    };
    put(
        "rust-result.txt",
        "100\nок\nALT7|2|10,11|20,21|30,31\n11:00",
        180,
    )?;
    put(
        "result.txt",
        "100\nок\nALT7|2|26,27|21,22|31,32\n11:01",
        120,
    )?;
    put("monitor-result.txt", "100\nок\nALT7|1|33|34|35\n11:02", 60)?;
    restore(&mut a);
    assert_eq!(a.data[0], [26, 27]);
    put("result.txt", "100\nок\nALT7|1|12|23|34\n11:01", 120)?;
    restore(&mut a);
    assert_eq!(a.data[0], [10, 11]);
    put("settings-changed", "", 150)?;
    restore(&mut a);
    assert_eq!(a.data[0], [33]);
    put("settings-changed", "", 10)?;
    restore(&mut a);
    assert!(a.data[0].is_empty());
    fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn final_proxy_report_is_drained_even_if_delivered_after_the_last_tick() {
    let mut a = App::new(true);
    let slot = Mutex::new(None);
    a.drain_proxy_result(&slot);
    let before = a.revision;
    *slot.lock().unwrap() = Some(("готов".into(), "v1".into()));
    a.drain_proxy_result(&slot);
    assert!(a.proxy_fresh);
    assert_eq!(a.tg_status, "готов");
    assert_eq!(a.tg_version, "v1");
    assert_eq!(a.revision, before.wrapping_add(1));
    assert!(slot.lock().unwrap().is_none());
    a.drain_proxy_result(&slot);
    assert_eq!(a.revision, before.wrapping_add(1));
}

#[test]
fn failed_scan_restores_only_verified_measurements() {
    let mut a = App::new(true);
    a.profile.alt = "general (ALT7)".into();
    a.apply("60\nподбор\nALT2|2|50,55|40,60|18,20\n12:40");
    let result = a.finished_result(Ok(()), "-1\nошибка запуска\n\n12:41");
    assert_eq!(result.unwrap_err().to_string(), "ошибка запуска");
    a.restore_measurement([
        "100\nготово\nALT2|1|10|20|30\n12:30".into(),
        "50\nподбор\nALT7|1|12|23|34\n12:20".into(),
        "100\nготово\nALT7|3|10,20|50|40\n12:10".into(),
        "100\nготово\nALT7|1|25|32|54\n12:00".into(),
    ]);
    assert_eq!(
        (&*a.alt, &*a.when, &*a.status),
        ("ALT7", "12:00", "ошибка запуска")
    );
    assert_eq!(a.data[0], [25]);
    assert_eq!(a.progress, -1);
    a.restore_measurement(std::iter::empty());
    assert!(a.when.is_empty() && a.data[0].is_empty());
}

#[test]
fn eye_history() {
    let mut a = App::new(true);
    let mut c = Canvas::new(912, 608);
    a.setup = false;
    a.render(&mut c, Main);
    for (x, id) in [
        (24, "check"),
        (316, "scan"),
        (504, "connected"),
        (556, "history"),
        (608, "updates"),
    ] {
        assert!(c
            .hits
            .iter()
            .any(|(r, name)| name == id && r.left == x && r.top == 512));
    }
    c.snap("connected");
    a.act(null_mut(), "history").unwrap();
    assert!(a.page == Table && a.work.is_none() && !a.toast);
    let names = [
        "general (ALT)",
        "general (EXP)",
        "general (FAKE TLS AUTO ALT4)",
        "general (SIMPLE FAKE ALT2)",
        "general",
    ]
    .map(String::from);
    a.alt = "FAKE TLS AUTO ALT4".into();
    a.profile.alt = names[2].clone();
    a.status = "Все тесты пройдены".into();
    a.progress = 100;
    a.reveal = Instant::now() - ms(800);
    a.fresh_measurement = true;
    a.data = parse("FAKE TLS AUTO ALT4|3|21,20,19|60,55,50|28,27,26");
    a.when = "24.12 14:01:02".into();
    a.populate_history(&names, "", String::new());
    assert_eq!(a.rows.len(), 5);
    assert_eq!(a.rows[0].1, a.data);
    assert!(a.rows[1..].iter().all(|(_, s)| s[0].is_empty()));
    assert!(a.history_stamp.contains(&a.when));
    for (page, file) in [
        (Table, "first-check"),
        (Main, "long-profile"),
        (Compact, "long-compact"),
        (Toast, "long-toast"),
    ] {
        let (x, y) = page.size();
        let mut c = Canvas::new(x, y);
        a.render(&mut c, page);
        c.snap(file);
    }
    a.populate_history(
        &names,
        "EXP|3|22,20,21|19,22,17|42,36,39\nALT|3|44,45,43|39,30,44|55,45,47",
        "23.12 20:31:40".into(),
    );
    assert!(a.history_stamp.contains("23.12 20:31:40"));
    assert_eq!(a.rows.iter().filter(|(_, s)| !s[0].is_empty()).count(), 2);
    a.populate_history(
        &names,
        "ALT\nEXP\nFAKE TLS AUTO ALT4",
        "25.12 03:15:15".into(),
    );
    assert_eq!(a.not_started.len(), 3);
    assert!(a.rows.iter().all(|(_, s)| s[0].is_empty()));
    assert!(a.history_stamp.contains("не запущено 3"));
    a.populate_history(
        &names,
        "ALT\nEXP|3|22,20,21|19,22,17|42,36,39",
        "25.12 03:16:00".into(),
    );
    assert_eq!(a.not_started, ["ALT"]);
    assert_eq!(a.rows.iter().filter(|(_, s)| !s[0].is_empty()).count(), 1);
    let all: Vec<_> = (1..=24).map(|i| format!("general (ALT{i})")).collect();
    a.populate_history(&all, "", String::new());
    a.act(null_mut(), "nextrows").unwrap();
    assert_eq!(a.offset, PROFILE_ROWS);
    a.act(null_mut(), "prevrows").unwrap();
    assert_eq!(a.offset, 0);
    a.data = Series::default();
    a.populate_history(&names, "", String::new());
    assert!(a.rows.iter().all(|(_, s)| s[0].is_empty()));
}

#[test]
fn animation_during_drag() {
    // SAFETY: The drag test owns the hidden window and uses it on its creating thread.
    unsafe {
        let h = create("HappyZapret.HiddenDragTest", false);
        assert!(!h.is_null());
        let mut drag = Drag::default();
        let mut c = Canvas::new(912, 608);
        let mut app = App::new(true);
        app.look = Look::default();
        app.art = Some(Art::load());
        let begin = Instant::now();
        drag.begin(h, POINT { x: 10, y: 15 });
        assert_eq!(GetCapture(), h);
        assert_ne!(SetTimer(h, 1, 100, None), 0);
        let mut frames = std::collections::HashSet::new();
        for i in 1..=5 {
            let mut msg = MSG::default();
            assert!(GetMessageW(&mut msg, h, WM_TIMER, WM_TIMER) > 0);
            msg.message = WM_MOUSEMOVE;
            msg.pt = POINT {
                x: 10 + i * 8,
                y: 15 + i * 4,
            };
            msg.wParam = 1;
            assert!(drag.handle(h, &msg));
            let mut r = RECT::default();
            GetWindowRect(h, &mut r);
            assert_eq!((r.left, r.top), (i * 8, i * 4));
            app.frame = app.art.as_ref().unwrap().frame(begin.elapsed());
            app.render(&mut c, Main);
            frames.insert(app.frame);
        }
        let up = MSG {
            message: WM_LBUTTONUP,
            ..Default::default()
        };
        assert!(drag.handle(h, &up));
        assert_ne!(GetCapture(), h);
        KillTimer(h, 1);
        DestroyWindow(h);
        assert!(frames.len() >= 3);
    }
}

#[test]
fn ui_window_drops_on_early_error() {
    fn fail_after_creation(handle: &mut HWND) -> Result<()> {
        // SAFETY: the hidden window is owned by a guard in this same scope.
        let window = UiWindow(unsafe { create("HappyZapret.WindowErrorTest", false) });
        *handle = window.0;
        bail!("test early return")
    }
    let mut handle = null_mut();
    assert!(fail_after_creation(&mut handle).is_err());
    assert!(!handle.is_null());
    // SAFETY: IsWindow checks the handle value without dereferencing it.
    assert_eq!(unsafe { IsWindow(handle) }, 0);
}

#[test]
fn navigation_preserves_window() {
    // SAFETY: The window and all RECT output buffers are owned by this test thread.
    unsafe {
        let h = create("HappyZapret.NavTest", false);
        assert!(!h.is_null());
        let mut cache = None;
        let mut current = Main;
        Main.canvas(h, &mut current, &mut cache).unwrap();
        let mut r = RECT::default();
        GetWindowRect(h, &mut r);
        let pos = (r.left + 3, r.top + 3);
        SetWindowPos(
            h,
            null_mut(),
            pos.0,
            pos.1,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        );
        let dims = (r.right - r.left, r.bottom - r.top);
        for page in [
            Settings, Updates, Folders, Details, Table, Diag, Main, Compact, Settings, Main,
        ] {
            page.canvas(h, &mut current, &mut cache).unwrap();
            GetWindowRect(h, &mut r);
            assert_eq!((r.left, r.top), pos);
            if page != Compact {
                assert_eq!((r.right - r.left, r.bottom - r.top), dims);
            }
        }
        DestroyWindow(h);
    }
}

#[test]
fn layout_matrix() {
    let mut a = App::new(true);
    a.look = Look::default();
    a.art = Some(Art::load());
    a.alt = "FAKE TLS AUTO ALT4".into();
    a.profile.alt = format!("general ({})", a.alt);
    a.data=parse("ALT|10|122,153,149,201,125,133,109,263,150,129|166,188,153,161,156,139,145,194,163,170|61,62,70,59,61,65,58,60,67,61|502|312|544|332|335|366|272|231|599");
    a.fresh_measurement = true;
    a.when = "24.12 16:04:51".into();
    a.reveal = Instant::now() - ms(900);
    a.progress = 100;
    a.status = "Все тесты пройдены".into();
    a.history_stamp = "Последнее сравнение   /   24.12 16:04:51".into();
    a.rows = (0..24)
        .map(|i| {
            (
                if i == 0 {
                    a.alt.clone()
                } else {
                    format!("ALT{i}")
                },
                a.data.clone(),
            )
        })
        .collect();
    a.dirs = (0..8)
        .map(|i| P::from(format!("C:/zapret/profile-{i}")))
        .collect();
    for scale in [1., 1.25, 1.5, 2.] {
        for page in [
            Main, Settings, Details, Diag, Table, Updates, Folders, Setup, Compact, Toast,
        ] {
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            a.offset = 0;
            a.render(&mut c, page);
            assert_eq!(
                c.hits.iter().filter(|(_, key)| key == "min").count(),
                usize::from(page != Toast)
            );
            for (i, (r, id)) in c.hits.iter().enumerate() {
                if id != "open" {
                    for (other, key) in &c.hits[..i] {
                        if key == "open" {
                            continue;
                        }
                        assert!(
                            r.right <= other.left
                                || other.right <= r.left
                                || r.top >= other.bottom
                                || other.top >= r.bottom,
                            "overlap {id} {key} {scale}"
                        );
                    }
                }
                assert!(
                    r.left >= 0
                        && r.top >= 0
                        && r.right <= (w as f64 * scale).round() as i32
                        && r.bottom <= (h as f64 * scale).round() as i32,
                    "{id} {scale}"
                );
                if !id.is_empty() && !id.starts_with("row") {
                    assert_eq!(c.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2), *id);
                }
            }
            if page == Table {
                assert_eq!(
                    c.hits
                        .iter()
                        .filter(|(_, key)| key.starts_with("row"))
                        .count(),
                    PROFILE_ROWS
                );
                assert!(c.hits.iter().any(|(_, key)| key == "nextrows"));
                a.offset = PROFILE_ROWS;
                a.render(&mut c, page);
                assert!(c.hits.iter().any(|(_, key)| key == "row23"));
                assert!(!c.hits.iter().any(|(_, key)| key == "nextrows"));
                assert!(c.hits.iter().any(|(_, key)| key == "prevrows"));
                a.offset = 0;
            }
            if page == Details {
                assert_eq!(
                    c.hits
                        .iter()
                        .filter(|(_, key)| key.starts_with("metric"))
                        .count(),
                    12
                );
            }
            if scale == 1.5 && page == Table {
                c.snap("table150");
            }
            if scale == 1.25 && page == Main {
                c.snap("main125");
            }
            if scale == 1. && page == Table {
                c.snap("last12");
            }
        }
    }
}
#[test]
fn art_size_comparison() {
    let art = Art::load();
    for frame in 0..8 {
        let mut c = Canvas::scaled(1040, 244, 1.);
        c.start();
        for (i, w) in [180, 196, 204, 216].into_iter().enumerate() {
            let x = i as i32 * 260;
            c.girl(&art, x + (260 - w) / 2, 100 - w * 5 / 12, frame, w);
            c.text(
                (x, 204, 260, 16),
                &format!("{w} × {}", w * 5 / 6),
                255,
                true,
                false,
                1,
            );
        }
        c.snap(&format!("art-options-{frame}"));
    }
}

#[test]
fn hero_stays_in_frame() {
    let mut app = App::new(true);
    app.look = Look::default();
    for scale in [1., 1.25, 1.5, 2.] {
        let mut c = Canvas::scaled(912, 608, scale);
        for kind in [0, 2] {
            app.look.art = kind;
            app.art = Some(if kind == 0 { Art::load() } else { Art::mask() });
            for frame in 0..if kind == 0 { 8 } else { 1 } {
                c.start();
                app.frame = frame;
                app.main_art(&mut c);
                assert!(
                    c.inside(618, 66, 880, 236),
                    "art {kind} frame {frame} scale {scale}"
                );
            }
        }
    }
}

#[test]
fn toast_sequence() {
    let mut a = App::new(true);
    a.look = Look::default();
    a.tg_status = "Порт 1443 открыт  ·  внешних TCP: 15".into();
    let mut c = Canvas::scaled(448, 224, 1.);
    a.apply("100\nALT · Все тесты пройдены\nALT|5|877,727,810,1197,658|769,569,909,701,696|125,114,108,124,107|1040|989");
    assert!(a.fresh_measurement);
    a.render(&mut c, Toast);
    c.snap("toast-result");
    for (state,name,fresh) in [
("0\nОжидаю сеть…","wait",false),
("13\nALT · Проверка · 2 из 5\nALT|2|877,727|769,569|125,114","progress",true),
("30\nПодбор 17 из 24 · FAKE TLS AUTO ALT","switch",false),
("100\nFAKE TLS AUTO ALT4 · Подбор завершён\nFAKE TLS AUTO ALT4|3|490,525,521|545,550,556|115,1153,479","final",true),
("-1\nПроверка отменена","cancel",false)]{
a.apply(state);
assert_eq!(a.fresh_measurement,fresh);
a.render(&mut c,Toast);
assert_eq!(c.hit(415,18),"dismiss");
assert_eq!(c.hit(300,170),"open");
c.snap(&format!("toast-{name}"));
}
}

#[test]
fn minimize_keeps_settings() {
    // SAFETY: The test creates, manipulates and destroys the same window here.
    unsafe {
        let h = create("HappyZapret.MinimizeTest", false);
        assert!(!h.is_null());
        let mut app = App::new(true);
        app.page = Settings;
        app.visible = true;
        assert!(!app.act(h, "min").unwrap());
        assert!(IsIconic(h) != 0 && app.visible && app.page == Settings);
        ShowWindow(h, SW_RESTORE);
        assert!(IsIconic(h) == 0 && app.page == Settings);
        DestroyWindow(h);
    }
}

#[test]
fn back_navigation() {
    let mut a = App::new(true);
    a.setup = false;
    a.look = Look::default();
    for page in [Settings, Updates, Folders, Table, Details, Diag] {
        assert!(page.returns_back());
        a.page = page;
        a.visible = true;
        assert!(!a.act(null_mut(), "close").unwrap());
        assert!(a.visible && a.page == Main);
    }
    a.page = Details;
    a.selected = Some(0);
    a.act(null_mut(), "close").unwrap();
    assert!(a.page == Table && a.selected.is_none());
    a.setup = true;
    a.page = Folders;
    a.act(null_mut(), "close").unwrap();
    assert!(a.page == Setup);
    for p in [Main, Compact, Setup, Toast] {
        assert!(!p.returns_back());
    }
}
#[test]
fn partial_matches_full() {
    for scale in [1., 1.25, 1.5, 2.] {
        for (p, name) in [
            (Main, "main"),
            (Setup, "setup"),
            (Settings, "settings"),
            (Compact, "compact"),
            (Toast, "toast"),
        ] {
            let mut a = App::new(p == Setup);
            a.look.motion = true;
            a.reveal = Instant::now() - ms(1000);
            let (w, h) = p.size();
            let mut c = Canvas::scaled(w, h, scale);
            let mut full = Canvas::scaled(w, h, scale);
            for kind in 0..3 {
                a.look.art = kind;
                a.art = Some(if kind == 2 { Art::mask() } else { Art::load() });
                a.frame = 0;
                a.art_time = 0.;
                a.render(&mut c, p);
                for f in [1, 4, 7] {
                    a.frame = f;
                    a.art_time = f as f64 / 10.;
                    a.refresh_art(&mut c, p);
                    a.render(&mut full, p);
                    let actual = c.pixels();
                    let expected = full.pixels();
                    for (i, (a1, b1)) in actual.iter().zip(&expected).enumerate() {
                        if a1 == b1 {
                            continue;
                        }
                        let row = (w as f64 * scale).round() as usize;
                        let x = i % row;
                        let y = i / row;
                        // Main clock can change between the two reference renders.
                        if p == Main
                            && (x as f64 / scale) > 435.
                            && (x as f64 / scale) < 536.
                            && y as f64 / scale < 95.
                        {
                            continue;
                        }
                        panic!("{name} scale {scale} kind {kind} frame {f} at {x},{y}")
                    }
                }
            }
        }
    }
}

#[test]
#[ignore]
fn backdrop_lab() {
    use windows_sys::Win32::Graphics::Gdi::*;
    // SAFETY: Both windows and the GDI capture objects stay on the creating thread.
    unsafe {
        let bg = create("HappyLab.Pattern", true);
        let h = create("HappyLab.Surface", false);
        let mut pattern = Canvas::scaled(400, 300, 1.);
        pattern.start();
        for x in 0..400 {
            if x < 150 || ((200..300).contains(&x) && (x / 5) % 2 == 0) {
                pattern.fill(x, 0, 1, 300, 255)
            }
        }
        SetWindowPos(bg, HWND_TOPMOST, 160, 160, 400, 300, SWP_NOACTIVATE);
        pattern.show(bg, 255, 255);
        ShowWindow(bg, SW_SHOWNOACTIVATE);
        let mut c = Canvas::scaled(340, 240, 1.);
        c.start();
        SetWindowPos(h, HWND_TOPMOST, 190, 190, 340, 240, SWP_NOACTIVATE);
        let composition = UiComposition::new();
        c.fill(284, 25, 30, 165, 255);
        let mut b = Surface::default();
        for (mode, blur) in [
            (15, 0),
            (15, 30),
            (15, 70),
            (15, 95),
            (15, 100),
            (15, 0),
            (60, 100),
        ] {
            let child = b.target(&composition, h, blur, 255);
            assert!(b.available());
            ShowWindow(h, SW_SHOWNOACTIVATE);
            for _ in 0..12 {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
                c.show(child, mode * 255 / 100, 255);
                thread::sleep(ms(50));
            }
            let dc = GetDC(null_mut());
            let pixels = (0..32)
                .map(|i| GetPixel(dc, 205 + i * 10, 280) & 255)
                .collect::<Vec<_>>();
            ReleaseDC(null_mut(), dc);
            println!("mode {mode}/{blur} {pixels:?}");
            assert!(pixels[28] > 245, "foreground faded");
            assert!(
                pixels[0].abs_diff(255 - mode * 255 / 100) < 6,
                "wrong transparency"
            );
            assert_eq!(
                WindowFromPoint(POINT { x: 260, y: 280 }),
                h,
                "mouse input blocked"
            );
            if blur == 100 {
                assert!(pixels[0] > pixels[31] + 15, "flat fill instead of backdrop");
                assert!(
                    pixels[8..14].windows(2).all(|p| p[0].abs_diff(p[1]) < 40),
                    "background edge not blurred"
                );
            }
        }

        // Recreate the old 95% opacity blend and compare it with variable blur.
        pattern.start();
        for y in (0..280).step_by(24) {
            pattern.t(36, y, 330, 16, "happy zapret   проверка соединения");
        }
        pattern.show(bg, 255, 255);
        let mut sample = Canvas::scaled(320, 400, 1.);
        for (i, (strength, fade, title)) in [
            (0, 255, "без размытия"),
            (30, 242, "раньше · 95%"),
            (70, 255, "сейчас · 70%"),
            (95, 255, "сейчас · 95%"),
        ]
        .into_iter()
        .enumerate()
        {
            c.start();

            let child = b.target(&composition, h, strength, fade);
            for _ in 0..10 {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
                c.show(child, 89, 255);
                thread::sleep(ms(50));
            }
            let dc = GetDC(null_mut());
            sample.capture_strip(dc, i as i32 * 100);
            sample.fill(0, i as i32 * 100, 320, 24, 28);
            sample.t(8, i as i32 * 100 + 3, 300, 15, title);
            ReleaseDC(null_mut(), dc);
        }
        let bytes = sample.pixels();
        for i in 0..4 {
            let area = &bytes[320 * (100 * i + 30)..320 * (100 * i + 95)];
            let edge = area
                .as_chunks::<320>()
                .0
                .iter()
                .flat_map(|row| row[15..305].windows(2))
                .map(|p| p[0].abs_diff(p[1]))
                .max()
                .unwrap();
            println!("text {i} max step {edge}");
            if i >= 2 {
                assert!(edge < 5, "sharp text leaking through blur");
            }
        }
        png::Encoder::new(fs::File::create("target/blur.png").unwrap(), 320, 400)
            .write_header()
            .unwrap()
            .write_image_data(&bytes)
            .unwrap();
        drop(b);
        DestroyWindow(h);
        DestroyWindow(bg);
    }
}

#[test]
fn stars_default_and_setup() {
    assert_eq!(Look::parse("").art, 1);
    assert_eq!(
        Look::parse("15 missing 75 0 0 1").opacity,
        Look::default().opacity
    );
    assert_eq!(
        Look::parse("15 75 0 0 1 3").opacity,
        Look::default().opacity
    );
    assert_eq!(Look::parse("15 3 0 0 1").blur, 65);
    assert_eq!(Look::parse("15 75 0 0 1").opacity, 15);
    assert_eq!(Look::parse("15 75 0 0 1").blur, 75);
    for scale in [1., 1.25, 1.5, 2.] {
        let c = Canvas::scaled(912, 608, scale);
        assert_eq!(c.slider(0, 95), 0);
        assert_eq!(c.slider((234. * scale) as i32, 100), 50);
        assert_eq!(c.slider(990, 95), 95);
    }
    for kind in 0..4 {
        let saved = Look::parse(&format!("35 1 {kind} 0 0"));
        assert_eq!(saved.art, kind);
        assert!(!saved.motion);
    }
    let mut setup = App::new(true);
    assert_eq!(Setup.size(), Main.size());
    assert_eq!(setup.look.art, 1);
    assert!(setup.art.is_none());
    let mut c = Canvas::scaled(912, 608, 1.);
    let mut frames = std::collections::HashSet::new();
    for step in 0..15 {
        setup.art_time = step as f64 / 10.;
        c.start();
        setup.refresh_art(&mut c, Setup);
        let frame = c.pixels();
        c.start();
        setup.refresh_art(&mut c, Main);
        assert!(frame == c.pixels());
        frames.insert(frame);
    }
    assert!(frames.len() >= 12);
}

#[test]
fn legacy_appearance_and_explicit_zero() {
    for (text, background, expected) in [
        ("90 0 1 0 1", Background::Blur, (65, 75)),
        ("90 0 1 0 1 v2", Background::Blur, (90, 0)),
        ("90 0 1 0 1", Background::Black, (90, 0)),
        ("42 1 1 0 1", Background::Blur, (65, 75)),
        ("", Background::Blur, (65, 75)),
    ] {
        let l = Look::from_saved(text, background);
        assert_eq!((l.opacity, l.blur), expected);
    }
}
#[test]
fn header_alignment_and_orbit() {
    let mut a = App::new(true);
    a.look = Look::default();
    a.work = Some(thread::spawn(|| Ok(())));
    for scale in [1., 1.25, 1.5, 2.] {
        let mut b = Canvas::scaled(100, 52, scale);
        b.start();
        b.window_button(0, 6, 40, "min");
        b.window_button(44, 6, 40, "back");
        let pixels = b.pixels();
        let center = |left: bool| {
            let mut rows = pixels
                .chunks((100. * scale) as usize)
                .enumerate()
                .filter(|(_, r)| {
                    r.iter()
                        .enumerate()
                        .any(|(x, v)| (x < (42. * scale) as usize) == left && *v > 0)
                })
                .map(|(y, _)| y);
            rows.next().unwrap() + rows.next_back().unwrap()
        };
        assert_eq!(center(true), center(false));
        for p in [Main, Setup, Compact] {
            let (w, h) = p.size();
            let mut c = Canvas::scaled(w, h, scale);
            let mut full = Canvas::scaled(w, h, scale);
            a.render(&mut c, p);
            for tick in 1..=16 {
                a.tick = tick;
                a.refresh_logo(&mut c, p);
                a.render(&mut full, p);
                let width = (w as f64 * scale).round() as usize;
                let limit = width * (54. * scale) as usize;
                if let Some(i) = c
                    .pixels()
                    .iter()
                    .zip(full.pixels())
                    .take(limit)
                    .position(|(x, y)| *x != y)
                {
                    panic!(
                        "width {w} scale {scale} tick {tick} mismatch at {},{}",
                        i % width,
                        i / width
                    );
                }
            }
        }
    }
}

#[test]
fn check_timer_stops_and_redraws() {
    let mut timer = CheckTimer::Idle;
    assert_eq!(timer.seconds(), None);
    timer = CheckTimer::Running(Instant::now() - ms(68000));
    timer.stop();
    assert!(matches!(timer, CheckTimer::Done(68)));
    for scale in [1., 1.25, 1.5, 2.] {
        let mut a = App::new(true);
        a.look = Look::default();
        a.progress = 90;
        a.status = "abc ".repeat(80);
        a.timer = CheckTimer::Done(3601);
        let mut c = Canvas::scaled(912, 608, scale);
        let mut full = Canvas::scaled(912, 608, scale);
        a.render(&mut c, Main);
        a.timer = CheckTimer::Done(68);
        c.fill(735, 454, 94, 25, 0);
        a.timer.draw(&mut c);
        a.render(&mut full, Main);
        let width = (912. * scale) as usize;
        let area = (454. * scale) as usize * width..(480. * scale) as usize * width;
        assert!(c.pixels()[area.clone()] == full.pixels()[area]);
    }
}

#[test]
fn progress_regions_match_full_frames() {
    for scale in [1., 1.25, 1.5, 2.] {
        for page in [Main, Compact, Setup, Toast] {
            let mut a = App::new(true);
            a.look = Look::default();
            a.look.motion = false;
            a.timer = CheckTimer::Done(68);
            let (w, h) = page.size();
            let mut c = Canvas::scaled(w, h, scale);
            let mut full = Canvas::scaled(w, h, scale);
            a.render(&mut c, page);
            for msg in [
                "7\nпроверяю профиль\n",
                "42\nподбор\nFAKE TLS AUTO ALT2|10|10,20,30,40,50,60,70,80,90,100|20,30,40|80,90,110\n25.12 01:23:45",
                "88\nпроверка · 3 из 3\nALT|3|110,95,85|-1,130,125|60,63,61\n25.12 01:23:48",
                "95\nповтор\nALT|3|110,95,85|-1,130,125|60,63,61\n25.12 01:23:48",
                "99\nфинал\n",
                "100\nготово\nALT|1|120|110|75\n25.12 01:23:50",
                "-1\nотмена\n",
            ] {
                let key = a.revision;
                let prev = a.reveal;
                a.apply(msg);
                assert_eq!(a.revision, key);
                let samples = prev != a.reveal;
                assert_eq!(samples, msg.contains('|') && !msg.starts_with("95"));
                let mut areas = Vec::new();
                a.refresh_report(&mut c,page,samples,|_, area| areas.push(area));
                if page == Main && !samples {
                    assert_eq!(areas, [(24, 452, 864, 43)]);
                }
                a.render(&mut full,page);
                assert_eq!(c.hits.len(), full.hits.len());
                for (r,id) in &full.hits {
                    assert!(c.hits.iter().any(|(b,k)| k == id && b.left == r.left && b.top == r.top));
                }
                let width = (w as f64 * scale).round() as usize;
                let actual = c.pixels();
                let expected = full.pixels();
                for (i,(v,e)) in actual.iter().zip(&expected).enumerate() {
                    if v == e { continue; }
                    let x = (i % width) as f64 / scale;
                    let y = (i / width) as f64 / scale;
                    if page == Main && (435.0..536.0).contains(&x) && (68.0..96.0).contains(&y) { continue; }
                    panic!("width {w} {scale}x at {x},{y}: {v} != {e} for {msg}");
                }
            }
        }
    }
}

#[test]
fn search_button_widths() {
    let mut a = App::new(true);
    a.look = Look::default();
    a.search.width = 1;
    let (w, h) = Settings.size();
    for scale in [1., 1.25, 1.5, 2.] {
        let mut c = Canvas::scaled(w, h, scale);
        for n in [1, 2, 4] {
            assert_eq!(a.search.width, n);
            a.render(&mut c, Settings);
            assert_eq!(c.hits.iter().filter(|(_, name)| name == "width").count(), 1);
            for (id, x, y, w) in [
                ("art0", 24, 360, 207),
                ("motion", 24, 408, 207),
                ("art-motion", 243, 408, 207),
                ("compact", 462, 408, 426),
                ("auto_update", 24, 456, 426),
                ("tg_start", 462, 456, 426),
                ("width", 24, 504, 207),
                ("watch-toggle", 243, 504, 207),
                ("swap-mode", 462, 504, 426),
                ("defaults", 24, 552, 207),
                ("close", 681, 552, 207),
                ("sample", 462, 263, 426),
            ] {
                let px = |v: i32| (v as f64 * scale).round() as i32;
                assert!(
                    c.hits.iter().any(|(r, key)| key == id
                        && (r.left, r.top, r.right, r.bottom)
                            == (px(x), px(y), px(x + w), px(y + 36))),
                    "{id} at {scale}"
                );
            }
            if scale == 1.25 && n == 2 {
                c.snap("settings125");
            }
            if scale == 1. && n == 4 {
                c.snap("settings4");
            }
            a.search.cycle();
        }
    }
}
