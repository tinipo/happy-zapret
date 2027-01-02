// The worker owns App::progress. The meter interpolates only the last
// confirmed interval. Network samples, cancellation and timing stay untouched.
const METER_MS: u128 = 240;
const SWEEP_MS: u128 = 340;
const TOAST_BAR: Strip = (18, 204, 412, 11);

#[derive(Default)]
struct SmoothMeter {
    job: Option<Instant>,
    start: Option<Instant>,
    from: i32,
    target: i32,
    raw: i32,
    value: i32,
    searching: bool,
}

impl SmoothMeter {
    fn sample(&self, now: Instant) -> i32 {
        let Some(start) = self.start else {
            return self.target;
        };
        let left = METER_MS.saturating_sub(now.saturating_duration_since(start).as_millis()) as i32;
        // Round the remaining distance up. The last pixel only appears at the end.
        let denom = (METER_MS * METER_MS) as i32;
        self.target - ((self.target - self.from) * left * left + denom - 1) / denom
    }

    fn advance(&mut self, now: Instant, job: Instant, raw: i32, status: &str, motion: bool) {
        let goal = raw.clamp(0, 100) * 100;
        let new_job = self.job != Some(job);
        let search = status.contains("начинаю подбор")
            || status.starts_with("подбор ×")
            || status.starts_with("Подбор ") && status.contains(" из ");
        // Startup can fall through to a separate profile contest. STATUS
        // is a single mailbox and the intermediate "starting" may be missed.
        let reset = new_job
            || raw <= 0
            || self.raw < 0
            || self.raw == 100 && raw < 100
            || !self.searching
                && raw < self.raw
                && (search || self.raw >= 40 && (1..=6).contains(&raw));
        if reset {
            self.start = None;
            self.target = 0;
            self.searching = false;
        }
        self.searching |= search;
        self.job = Some(job);
        self.raw = raw;
        let value = self.sample(now);
        // Finalists can report 82,76,82 or 95,89,95 in the same contest.
        // Control reports 98/99 describe cancellation/restore, never a success.
        if !motion || matches!(raw, 98 | 99) || raw <= 0 || (new_job && raw == 100) {
            self.start = None;
            self.target = goal;
            self.value = goal;
        } else {
            if goal > self.target {
                self.from = value;
                self.target = goal;
                self.start = Some(now);
            }
            self.value = value;
            if value == self.target {
                self.start = None;
            }
        }
    }
}

#[derive(Default)]
struct ToastFx {
    changed: Option<Instant>,
    completed: Option<Instant>,
    previous: Option<String>,
    page: usize,
    frame: ToastFrame,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct ToastFrame {
    sweep: Option<FlightFrame>,
    plus: i32,
    arrows: usize,
}

impl App {
    fn tick_meter(&mut self, now: Instant) {
        let fx = &mut self.terminal.toast_fx;
        let meter = &mut self.terminal.meter;
        if self.progress == 100
            && self.fresh_measurement
            && self.toast
            && self.notice.is_none()
            && self.look.motion
        {
            if meter.raw != 100 && meter.job == Some(self.operation_started) {
                fx.completed = Some(now);
            }
        } else {
            fx.completed = None;
        }
        meter.advance(
            now,
            self.operation_started,
            self.progress,
            &self.status,
            self.look.motion,
        );
    }

    fn toast_phase(&self, now: Instant) -> ToastFrame {
        let mut frame = ToastFrame {
            arrows: 3,
            ..Default::default()
        };
        if !self.look.motion {
            return frame;
        }
        let fx = &self.terminal.toast_fx;
        let entry = if self.notice.is_some() {
            fx.changed.unwrap_or(self.appeared).max(self.appeared)
        } else {
            self.appeared
        };
        let age = now.saturating_duration_since(entry).as_millis();
        let left = self.until.map_or(u128::MAX, |end| {
            end.saturating_duration_since(now).as_millis()
        });
        let leaving = left < SWEEP_MS;
        let t = if leaving { SWEEP_MS - left } else { age };
        if t < SWEEP_MS {
            frame.sweep = Some(FlightFrame {
                line: (18, 39, 412),
                flow: if leaving { Flow::Back } else { Flow::Forward },
                prompt: false,
                step: (t * (FLIGHT_MS / MOTION_TICK) / SWEEP_MS) as i32,
            });
        }
        let switched = self.notice.is_some() && fx.previous.is_some();
        let flash = if switched {
            Some(age)
        } else if self.notice.is_none() {
            fx.completed
                .map(|end| now.saturating_duration_since(end).as_millis())
        } else {
            None
        };
        if let Some(t) = flash.filter(|t| *t < 320) {
            frame.plus = (320 - t as i32).min(225) * 255 / 225;
        }
        if switched {
            frame.arrows = (age / 85).min(3) as usize;
        }
        frame
    }

    fn progress_visible(&self) -> bool {
        #[cfg(feature = "motion-preview")]
        if self.preview_checking() {
            return true;
        }
        self.work.is_some() && self.job != "watch"
    }

    fn meter_area(&self, page: Page) -> Option<Strip> {
        if self.terminal.message.is_some() {
            return None;
        }
        match page {
            Setup => Some((34, 501, 844, 3)),
            Updates if matches!(self.job.as_str(), "self" | "update-tg" | "latest") => {
                Some((34, 354, 844, 3))
            }
            Main | Compact
                if self.progress_visible()
                    && !matches!(self.job.as_str(), "watch" | "service-ui" | "accept")
                    && self.terminal.pending.is_none()
                    && !(self.terminal.zoom && page == Main) =>
            {
                Some(if page == Compact {
                    (18, 251, 394, 3)
                } else {
                    (34, 422, 844, 3)
                })
            }
            _ => None,
        }
    }

    fn effects_delay(&self, delay: u128, minimized: bool) -> u128 {
        if !self.terminal.enabled || !self.look.motion {
            return delay;
        }
        let fx = &self.terminal.toast_fx;
        let fading = self.toast
            && (fx.frame.sweep.is_some()
                || fx.frame.plus != 0
                || self.appeared.elapsed() < ms(350)
                || self.notice.is_some() && fx.changed.is_some_and(|t| t.elapsed() < ms(350))
                || self
                    .until
                    .is_some_and(|t| t.saturating_duration_since(Instant::now()) <= ms(380)));
        let meter = &self.terminal.meter;
        let moving = (meter.start.is_some() || meter.raw != self.progress)
            && ((self.toast && self.notice.is_none())
                || (self.visible && !minimized && self.meter_area(self.page).is_some()));
        if fading || moving {
            delay.min(MOTION_TICK)
        } else {
            delay
        }
    }

    fn meter_value(&self) -> i32 {
        let meter = &self.terminal.meter;
        if self.look.motion
            && meter.job == Some(self.operation_started)
            && meter.raw == self.progress
        {
            meter.value
        } else {
            self.progress.clamp(0, 100) * 100
        }
    }

    fn display_percent(&self) -> i32 {
        if self.look.motion
            && self.terminal.meter.raw == self.progress
            && self.terminal.meter.job == Some(self.operation_started)
        {
            self.terminal.meter.target / 100
        } else {
            self.progress.clamp(0, 100)
        }
    }

    fn paint_meter(&self, c: &Canvas, page: Page) {
        let toast = page == Toast;
        let (x, y, w, _) = if toast {
            let (x, y, w, h) = TOAST_BAR;
            c.fill(x, y, w, h, 0);
            (x, y + 4, w, 3)
        } else if let Some(area) = self.meter_area(page) {
            area
        } else {
            return;
        };
        c.fill(x, y, w, 3, 44);
        let filled = self.meter_value() * w / 10_000;
        if filled <= 0 {
            return;
        }
        c.fill(x, y, filled, 3, c.accent);
        // The tail stays INSIDE the confirmed fill. Nothing runs in a loop
        // between measurements, and no animation implies a successful check.
        if toast && self.look.motion && self.terminal.meter.start.is_some() && self.progress > 0 {
            for (i, &ch) in b">>*=+:..".iter().enumerate() {
                let cx = x + filled - 4 - i as i32 * 7;
                if cx < x + 3 {
                    break;
                }
                c.fill(cx - 3, y, 7, 3, spark_ink(c.accent, 35 + i as i32 * 12));
                c.spark(cx, y + 1, ch, c.accent);
            }
        }
    }
}
