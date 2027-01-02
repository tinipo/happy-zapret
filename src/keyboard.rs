//! Input for the custom-drawn controls. Hit rectangles are physical pixels.
use super::*;

impl App {
    pub(super) fn action_blocked(&self, id: &str) -> bool {
        if self.job == "watch"
            && (matches!(
                id,
                "details"
                    | "history"
                    | "diag"
                    | "rating"
                    | "prevrows"
                    | "nextrows"
                    | "tails"
                    | "updates"
                    | "auto"
            ) || id.starts_with("row")
                || id.starts_with("bar")
                || id.starts_with("metric-open"))
        {
            return false;
        }
        self.work.is_some()
            && !(id == "offer-apply" && self.job == "watch" && self.accept_queued.is_none())
            && !id.starts_with("support-")
            && !id.starts_with("color-")
            && !matches!(
                id,
                "later"
                    | "releases"
                    | "open"
                    | "dismiss"
                    | "toast-next"
                    | "toast-prev"
                    | "cancel"
                    | "min"
                    | "watch-toggle"
                    | "monitor"
                    | "selection"
                    | "service"
                    | "filters"
                    | "lists"
                    | "mode-off"
                    | "settings"
                    | "close"
                    | "root"
                    | "log"
                    | "exit"
                    | "custom-color"
                    | "bg-blur"
                    | "bg-black"
                    | "trans"
                    | "strength"
                    | "defaults"
                    | "opacity+"
                    | "opacity-"
                    | "blur-"
                    | "blur+"
                    | "art-motion"
                    | "motion"
                    | "compact"
                    | "expand"
                    | "art0"
                    | "art1"
                    | "art2"
                    | "art3"
                    | "small"
                    | "auto_update"
                    | "zap-notify"
                    | "tg-notify"
                    | "tg_start"
            )
    }

    fn focusable(&self, id: &str) -> bool {
        // Bars have the same action as the service surrounding them. Skip
        // individual samples and read-only hover rows in the details view.
        let blocked = id.is_empty()
            || id.starts_with("bar")
            || (id.starts_with("metric") && !id.starts_with("metric-open"))
            || self.action_blocked(id)
            || (id == "close" && (self.job == "self" || (self.setup && self.work.is_some())));
        #[cfg(feature = "terminal")]
        let blocked = blocked
            || (self.terminal.offline
                && !MOTION_PREVIEW
                && !offline_action(id)
                && !matches!(id, "trans" | "strength"));
        !blocked
    }

    pub(super) fn idle_minimized(&self, minimized: bool) -> bool {
        #[cfg(feature = "terminal")]
        if self.terminal.zap_check.is_some() || self.terminal.tg_check.is_some() {
            return false;
        }
        minimized
            && self.visible
            && !self.toast
            && self.work.is_none()
            && self.lookup.is_none()
            && self.probing.is_none()
            && self.login.proxy.is_none()
            && self.accept_queued.is_none()
    }
}

// Several controls share an action, e.g. the back arrow and the footer.
// Retaining the bounds prevents a mouse release or key from hitting its twin.
#[derive(PartialEq, Eq)]
pub(super) struct Target {
    page: Page,
    id: String,
    bounds: [i32; 4],
}

impl Target {
    #[cfg(feature = "terminal")]
    pub(super) fn is_offer(&self) -> bool {
        matches!(self.id.as_str(), "offer-apply" | "offer-decline")
    }

    fn new(page: Page, r: &RECT, id: &str) -> Self {
        Self {
            page,
            id: id.into(),
            bounds: [r.left, r.top, r.right, r.bottom],
        }
    }
    fn matches(&self, page: Page, r: &RECT, id: &str) -> bool {
        self.page == page && self.id == id && self.bounds == [r.left, r.top, r.right, r.bottom]
    }
    pub(super) fn at(c: &Canvas, page: Page, x: i32, y: i32) -> Option<Self> {
        let (r, id) = c
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.left <= x && x < r.right && r.top <= y && y < r.bottom)?;
        (!id.is_empty()).then(|| Self::new(page, r, id))
    }
    pub(super) fn release(self, c: &Canvas, page: Page, x: i32, y: i32, captured: bool) -> bool {
        captured && Self::at(c, page, x, y).as_ref() == Some(&self)
    }
}

#[derive(Default)]
pub(super) struct Keyboard(Option<Target>);

impl Keyboard {
    #[cfg(feature = "terminal")]
    pub(super) fn clear_offer(&mut self) {
        if self.0.as_ref().is_some_and(Target::is_offer) {
            self.clear();
        }
    }

    pub(super) fn active(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn clear(&mut self) -> bool {
        self.0.take().is_some()
    }

    fn current<'a>(&'a self, app: &App, c: &Canvas) -> Option<&'a Target> {
        self.0.as_ref().filter(|target| {
            app.focusable(&target.id)
                && c.hits.iter().any(|(r, id)| target.matches(app.page, r, id))
        })
    }

    pub(super) fn advance(&mut self, app: &App, c: &mut Canvas, reverse: bool) {
        let mut controls: Vec<_> = c.hits.iter().filter(|(_, id)| app.focusable(id)).collect();
        controls.sort_by_key(|(r, id)| {
            // Reach content first and leave the title-bar buttons until last.
            let window = matches!(id.as_str(), "min" | "close") && r.top < (48. * c.scale) as i32;
            (window, r.top, r.left)
        });
        if controls.is_empty() {
            self.clear();
            c.hot.clear();
            return;
        }
        let index = controls
            .iter()
            .position(|(r, id)| self.0.as_ref().is_some_and(|t| t.matches(app.page, r, id)));
        let n = controls.len();
        let next = if reverse {
            (index.unwrap_or(0) + n - 1) % n
        } else {
            index.map_or(0, |i| (i + 1) % n)
        };
        let Some((r, id)) = controls.get(next).copied() else {
            return;
        };
        c.hot.clone_from(id);
        self.0 = Some(Target::new(app.page, r, id));
    }

    pub(super) fn action(&self, app: &App, c: &Canvas, key: u16, repeat: bool) -> Option<String> {
        let id = self.current(app, c)?.id.as_str();
        // The transparency scale increases as saved opacity decreases.
        let action = match (id, key) {
            ("trans", VK_LEFT) => "opacity+",
            ("trans", VK_RIGHT) => "opacity-",
            ("strength", VK_LEFT) => "blur-",
            ("strength", VK_RIGHT) => "blur+",
            ("trans" | "strength", _) => return None,
            (_, VK_RETURN | VK_SPACE) if !repeat => return Some(id.into()),
            _ => return None,
        };
        c.hits
            .iter()
            .any(|(_, id)| id == action)
            .then(|| action.into())
    }

    pub(super) fn draw(&mut self, app: &App, c: &mut Canvas, clip: Option<(i32, i32, i32, i32)>) {
        let Some(target) = self.current(app, c) else {
            if self.clear() {
                c.hot.clear();
            }
            return;
        };
        let [x, y, right, bottom] = target.bounds.map(|v| (v as f64 / c.scale).round() as i32);
        // Keep the frame outside the hit rectangle: animation-only repaints
        // of a button or the artwork must not erase the keyboard indicator.
        #[cfg(feature = "terminal")]
        let ink = c.accent;
        #[cfg(not(feature = "terminal"))]
        let ink = 255;
        let (w, h) = (right - x, bottom - y);
        // GDI replaces the alpha channel. Never touch pixels outside the
        // rectangle whose alpha will be recomputed by Canvas::show_art.
        let line = |x: i32, y: i32, w: i32, h: i32, color| {
            if let Some((l, t, cw, ch)) = clip {
                let (r, b) = ((x + w).min(l + cw), (y + h).min(t + ch));
                let (x, y) = (x.max(l), y.max(t));
                if r > x && b > y {
                    c.fill(x, y, r - x, b - y, color);
                }
            } else {
                c.fill(x, y, w, h, color);
            }
        };
        for (inset, color) in [(2, 1), (1, ink)] {
            line(x - inset, y - inset, w + 2 * inset, 1, color);
            line(x - inset, bottom + inset - 1, w + 2 * inset, 1, color);
            line(x - inset, y - inset, 1, h + 2 * inset, color);
            line(right + inset - 1, y - inset, 1, h + 2 * inset, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut a = App::new(false);
        a.page = Settings;
        a.look = Look::default();
        a.look.background = Background::Blur;
        #[cfg(feature = "terminal")]
        {
            a.terminal.enabled = true;
            a.terminal.color = WHITE;
        }
        a
    }

    #[test]
    fn tab_order_wraps_and_does_not_confirm_on_repeat() {
        let mut a = app();
        let mut c = Canvas::scaled(912, 608, 1.);
        // The native renderer registers title controls before content.
        c.target(860, 12, 40, 36, "close");
        c.target(30, 70, 32, 36, "");
        c.target(180, 70, 90, 36, "scan");
        c.target(70, 70, 90, 36, "motion");
        let mut keys = Keyboard::default();
        c.hot = "scan".into();
        assert_eq!(keys.action(&a, &c, VK_RETURN, false), None);
        keys.advance(&a, &mut c, false);
        assert_eq!(c.hot, "motion");
        keys.advance(&a, &mut c, true);
        assert_eq!(c.hot, "close");
        keys.advance(&a, &mut c, true);
        assert_eq!(
            keys.action(&a, &c, VK_SPACE, false).as_deref(),
            Some("scan")
        );
        assert_eq!(keys.action(&a, &c, VK_SPACE, true), None);
        assert_eq!(keys.action(&a, &c, VK_RETURN, true), None);
        a.page = Main;
        assert_eq!(keys.action(&a, &c, VK_RETURN, false), None);
        a.page = Settings;
        c.hits.clear();
        assert_eq!(keys.action(&a, &c, VK_SPACE, false), None);
        keys.advance(&a, &mut c, false);
        assert!(!keys.active() && c.hot.is_empty());
    }

    #[test]
    fn pointer_release_requires_same_control_page_and_capture() {
        let mut c = Canvas::scaled(912, 608, 1.5);
        c.target(10, 10, 80, 36, "close");
        c.target(10, 50, 80, 36, "close");
        c.target(10, 90, 80, 36, "scan");
        c.target(10, 130, 80, 36, "");
        let press = |canvas: &Canvas| Target::at(canvas, Main, 25, 30).unwrap();
        assert!(press(&c).release(&c, Main, 50, 55, true));
        assert!(!press(&c).release(&c, Main, 50, 55, false));
        assert!(!press(&c).release(&c, Main, 50, 80, true));
        assert!(!press(&c).release(&c, Main, 50, 150, true));
        assert!(!press(&c).release(&c, Settings, 50, 55, true));
        assert!(Target::at(&c, Main, 50, 210).is_none());
        let pressed = press(&c);
        c.target(10, 10, 80, 36, "cancel");
        assert!(!pressed.release(&c, Main, 50, 55, true));
    }

    #[test]
    fn settings_focus_and_slider_keys_follow_live_hits_at_each_scale() {
        let a = app();
        for scale in [1., 1.25, 1.5, 2.] {
            let mut c = Canvas::scaled(912, 608, scale);
            a.render(&mut c, Settings);
            let count = c.hits.iter().filter(|(_, id)| a.focusable(id)).count();
            let mut keys = Keyboard::default();
            let mut sliders = 0;
            for _ in 0..count {
                keys.advance(&a, &mut c, false);
                let (l, r) = match c.hot.as_str() {
                    "trans" => ("opacity+", "opacity-"),
                    "strength" => ("blur-", "blur+"),
                    _ => continue,
                };
                sliders += 1;
                assert_eq!(keys.action(&a, &c, VK_LEFT, false).as_deref(), Some(l));
                assert_eq!(keys.action(&a, &c, VK_RIGHT, false).as_deref(), Some(r));
                assert_eq!(keys.action(&a, &c, VK_RETURN, false), None);
                let before = c.pixels();
                keys.draw(&a, &mut c, None);
                assert!(before != c.pixels(), "missing focus at scale {scale}");
            }
            assert_eq!(sliders, 2);
        }
        let mut c = Canvas::scaled(912, 608, 1.);
        c.target(160, 224, 150, 35, "trans");
        c.target(326, 224, 34, 34, "");
        c.target(426, 224, 34, 34, "opacity-");
        let mut keys = Keyboard::default();
        keys.advance(&a, &mut c, false);
        assert_eq!(keys.action(&a, &c, VK_LEFT, false), None);
    }

    #[test]
    fn minimized_idle_excludes_work_notifications_and_hidden_exit() {
        let mut a = app();
        assert!(a.idle_minimized(true));
        assert!(!a.idle_minimized(false));
        a.visible = false;
        assert!(!a.idle_minimized(true));
        a.visible = true;
        a.toast = true;
        assert!(!a.idle_minimized(true));
        a.toast = false;
        a.work = Some(thread::spawn(|| Ok(())));
        assert!(!a.idle_minimized(true));
        assert!(a.action_blocked("scan") && !a.focusable("scan"));
        assert!(a.focusable("cancel") && a.focusable("motion") && a.focusable("trans"));
        a.work.take().unwrap().join().unwrap().unwrap();
    }
}
