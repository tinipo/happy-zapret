// A single strip of the current view moves. No previous screen, hit map,
// thread or queued event is kept alive during a transition.
const FLIGHT_MS: u128 = 360;
const MOTION_TICK: u128 = 20;
type Strip = (i32, i32, i32, i32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Forward,
    Back,
    Open,
    Fold,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewKey {
    page: Page,
    zoom: bool,
    filters: bool,
}

impl App {
    fn view_key(&self) -> ViewKey {
        ViewKey {
            page: self.page,
            zoom: self.terminal.zoom,
            filters: self.page == Service && self.terminal.controls.filters,
        }
    }

    // Only react to a successful state change, including actions consumed
    // early by the update and service screens.
    fn choice(&self, id: &str) -> Option<usize> {
        Some(match (self.page, id) {
            (Settings, "bg-blur" | "bg-black") => self.look.background as usize,
            (Settings | Main, "art0" | "art1" | "art2" | "art3") => self.look.art,
            (Settings | Selection, "threads1" | "threads2" | "threads4") => self.search.width,
            (Settings, "motion") => self.look.motion as usize,
            (Settings, "art-motion") => self.look.animate_art as usize,
            (Settings, "compact") => self.look.compact as usize,
            (Settings, "auto") => self.auto as usize,
            (Settings, "tg_start") => self.tg_start as usize,
            (Settings, "watch-toggle") => self.search.enabled as usize,
            (Settings, id) if id.starts_with("color-") => self.terminal.color as usize,
            (Monitor, "mode-off" | "mode-auto" | "mode-manual") => {
                if self.search.enabled {
                    self.search.auto as usize
                } else {
                    2
                }
            }
            (Updates, _) => {
                self.update_choices()[UPDATE_SWITCHES.iter().position(|v| *v == id)?] as usize
            }
            _ => return None,
        })
    }

    fn feedback(&mut self, before: ViewKey, choice: Option<usize>, id: &str) {
        if !self.terminal.enabled
            || !self.look.motion
            || !self.visible
            || self.terminal.message.is_some()
        {
            self.terminal.stop_motion();
            return;
        }
        let after = self.view_key();
        if after != before
            || (after.page == Monitor && choice.is_some() && self.choice(id) != choice)
        {
            self.terminal.effect = None;
            self.terminal.flight = Some(Flight::new(before, after, id));
        } else if choice.is_some() && self.choice(id) != choice {
            self.terminal.changing.clear();
            self.terminal.changing.push_str(id);
            self.terminal.effect = Some(Instant::now());
        }
    }

    fn motion_frame(&mut self) -> Option<FlightFrame> {
        let flight = self.terminal.flight?;
        let frame = flight.frame(flight.start.elapsed()).filter(|_| {
            self.look.motion && self.terminal.message.is_none() && flight.view == self.view_key()
        });
        if frame.is_none() {
            self.terminal.flight = None;
        }
        frame
    }
}

impl Terminal {
    fn stop_motion(&mut self) {
        self.flight = None;
        self.effect = None;
    }
}

#[derive(Clone, Copy)]
struct Flight {
    start: Instant,
    view: ViewKey,
    flow: Flow,
    line: (i32, i32, i32),
}

impl Flight {
    fn new(before: ViewKey, view: ViewKey, id: &str) -> Self {
        let tabs = before.page == Service && view.page == Service;
        let line = match (view.page, id) {
            (Monitor, "mode-manual") => (34, 154, 844),
            (Monitor, "mode-auto") => (34, 242, 844),
            (Monitor, "mode-off") => (34, 330, 844),
            (Service, _) if tabs => (34, 135, 844),
            (Table | Details | Diag, _) => (34, 57, 844),
            (Compact, _) => (18, 48, 394),
            _ => (34, 60, 844),
        };
        let tab = |p| match p {
            Details => 1,
            Table => 2,
            Diag => 3,
            _ => 0,
        };
        let flow = if view.zoom || id == "expand" || id.starts_with("mode-") {
            Flow::Open
        } else if before.zoom || id == "small" {
            Flow::Fold
        } else if matches!(id, "close" | "lists")
            || tab(view.page) > 0 && tab(view.page) < tab(before.page)
        {
            Flow::Back
        } else {
            Flow::Forward
        };
        Self {
            start: Instant::now(),
            view,
            flow,
            line,
        }
    }

    fn frame(self, elapsed: Duration) -> Option<FlightFrame> {
        let t = elapsed.as_millis();
        (t < FLIGHT_MS).then_some(FlightFrame {
            line: self.line,
            flow: self.flow,
            prompt: self.line.1 == 60 && !self.view.zoom && self.view.page != Main,
            step: (t / MOTION_TICK) as i32,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FlightFrame {
    line: (i32, i32, i32),
    flow: Flow,
    prompt: bool,
    step: i32,
}

// Colours tagged for the terminal are RGB even when the resulting blue
// component is the only one left. Fade toward the dark surface in RGB.
fn spark_ink(rgb: u32, strength: i32) -> u32 {
    let factor = strength.clamp(0, 255) as u32;
    [0, 8, 16].into_iter().fold(0x1000000, |sum, shift| {
        sum | ((((rgb >> shift) & 255) * factor / 255) << shift)
    })
}

impl FlightFrame {
    // The title starts at x=408. Leave the live clock (through x=381)
    // alone. The prompt has its own slower four-frame cadence.
    fn prompt(self) -> Option<(&'static str, i32)> {
        (self.prompt && self.step < 16)
            .then(|| [(">", 180), (">_", 255), (">_", 215), (":", 138)][self.step as usize / 4])
    }

    fn draw_prompt(c: &mut Canvas, prompt: Option<(&str, i32)>) -> Strip {
        let area = (382, 18, 24, 22);
        c.fill(area.0, area.1, area.2, area.3, 0);
        if let Some((text, value)) = prompt {
            c.text(
                (382, 18, 24, 16),
                text,
                spark_ink(c.accent, value),
                true,
                true,
                1,
            );
        }
        area
    }

    fn draw(self, c: &Canvas, clear: bool) -> Strip {
        let (x, y, w) = self.line;
        let strip = (x + 6, y - 4, w - 12, 9);
        // Keep the fixed + caps and every neighbouring focus outline intact.
        c.fill(strip.0, strip.1, strip.2, strip.3, 0);
        c.fill(strip.0, y, strip.2, 1, 77);
        if clear {
            return strip;
        }
        let count = (FLIGHT_MS / MOTION_TICK) as i32;
        let t = self.step;
        let u = (t + 1) as f32 / count as f32;
        let ease = u * (1.55 - 0.55 * u);
        let fade = ((count - t) * 55).min(255);
        let sweep = |from: i32, to: i32| {
            let sign = (to - from).signum();
            let head = from + ((to - from) as f32 * ease).round() as i32;
            let arrow = if sign > 0 { b'>' } else { b'<' };
            let tail = b">>*=+=--:+-:..-:. . .";
            let step = if (to - from).abs() < 500 { 7 } else { 10 };
            for (i, &ch) in tail.iter().enumerate() {
                let i = i as i32;
                let cx = head - sign * i * step;
                if cx < from.min(to) || cx > from.max(to) {
                    break;
                }
                let v = (255 - (i - 3).max(0) * 11) * fade / 255;
                let mark = if ch == b'>' { arrow } else { ch };
                let color = spark_ink(c.accent, v);
                c.fill(cx - 3, y, 7, 1, (77 - fade * 55 / 255) as u32);
                c.spark(cx, y, mark, color);
                if i == 2 {
                    c.fill(cx - 4, y, 9, 1, color);
                    c.fill(cx, y - 4, 1, 9, color);
                }
                if matches!(i, 2 | 4 | 9 | 13) {
                    // A one-pixel dot at y+4 can round beyond the strip at 75% DPI.
                    let offset = if (i + t / 2) % 2 == 0 { 3 } else { -3 };
                    c.spark(cx + 2, y + offset, b'.', spark_ink(c.accent, v * 3 / 4));
                }
            }
        };
        let (l, mid, r) = (x + 11, x + w / 2, x + w - 11);
        match self.flow {
            Flow::Forward => sweep(l, r),
            Flow::Back => sweep(r, l),
            Flow::Open => {
                sweep(mid - 4, l);
                sweep(mid + 4, r);
            }
            Flow::Fold => {
                sweep(l, mid - 4);
                sweep(r, mid + 4);
            }
        }
        strip
    }
}

impl App {
    // Animate the margins, never replace a check mark with a transient value.
    fn switch_sparks(&self, c: &Canvas, id: &str, (x, y, w, h): Strip) {
        if !self.look.motion || id != self.terminal.changing {
            return;
        }
        let Some(t) = self.terminal.pulse() else {
            return;
        };
        let t = t as i32;
        let cy = y + h / 2;
        let outward = match id {
            "compact" => self.look.compact,
            "auto" => self.auto,
            "tg_start" => self.tg_start,
            "watch-toggle" => self.search.enabled,
            "art-motion" => self.look.animate_art,
            "motion" => self.look.motion,
            _ => return,
        };
        if w < 200 {
            for sign in [-1, 1] {
                let cx = x + w / 2 + sign * (8 + 9 * if outward { t } else { 5 - t });
                c.spark(cx, y + 5, b'+', spark_ink(c.accent, (6 - t) * 50));
            }
            return;
        }
        for sign in [-1, 1] {
            let edge = if sign < 0 { x } else { x + w };
            let dir = if outward { sign } else { -sign };
            let cx = edge - sign * (12 + 7 * if outward { 5 - t } else { t });
            let mark = if t >= 4 {
                b'+'
            } else if dir > 0 {
                b'>'
            } else {
                b'<'
            };
            let color = spark_ink(c.accent, (6 - t) * 60);
            c.spark(cx, cy, mark, color);
            for (dx, ch, gain) in [(8, b':', 32), (16, b'.', 23)] {
                let pos = cx - dir * dx;
                if (pos - edge).abs() >= 5 && (pos - edge).signum() == -sign {
                    c.spark(pos, cy, ch, spark_ink(c.accent, (6 - t) * gain));
                }
            }
        }
    }

    // A swatch has no text to animate. Emit two tiny stars in the empty
    // gap beneath the swatches, clear of the slider and keyboard outline.
    fn palette_sparks(&self, c: &Canvas) -> Strip {
        let area = (133, 213, 302, 9);
        c.fill(area.0, area.1, area.2, area.3, 0);
        if let (Some(t), Some(i)) = (
            self.terminal.pulse(),
            PALETTE.iter().position(|v| *v == self.terminal.color),
        ) {
            let t = t as i32;
            let center = 161 + 33 * i as i32;
            for sign in [-1, 1] {
                c.spark(
                    center + sign * (4 + 4 * t),
                    217,
                    if t < 3 { b'*' } else { b'+' },
                    spark_ink(c.accent, (6 - t) * 50),
                );
            }
        }
        area
    }

    fn update_sparks(&self, c: &Canvas, index: usize) -> Strip {
        let y = 106 + 70 * index as i32;
        let area = (224, y + 10, 102, 9);
        c.fill(area.0, area.1, area.2, area.3, 0);
        if self.look.motion && self.terminal.changing == UPDATE_SWITCHES[index] {
            if let Some(t) = self.terminal.pulse() {
                let t = t as i32;
                let on = self.update_choices()[index];
                let dir = if on { 1 } else { -1 };
                let head = if on { 232 } else { 318 };
                let ch = if on { b'>' } else { b'<' };
                for (i, glyph) in [ch, b'+', b':', b'.'].into_iter().enumerate() {
                    let x = head + dir * (16 * t - 10 * i as i32);
                    if (228..=322).contains(&x) {
                        c.spark(
                            x,
                            y + 14,
                            glyph,
                            spark_ink(c.accent, (6 - t) * (65 - 12 * i as i32)),
                        );
                    }
                }
            }
        }
        area
    }
}
