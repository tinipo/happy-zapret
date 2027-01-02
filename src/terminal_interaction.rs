// In read-only preview mode only the preview's own look can be saved.
fn offline_action(id: &str) -> bool {
    matches!(
        id,
        "" | "close"
            | "min"
            | "open"
            | "dismiss"
            | "details"
            | "history"
            | "diag"
            | "tails"
            | "prevrows"
            | "nextrows"
            | "settings"
            | "service"
            | "monitor"
            | "selection"
            | "filters"
            | "lists"
            | "sample"
            | "motion"
            | "art-motion"
            | "compact"
            | "expand"
            | "small"
            | "bg-blur"
            | "bg-black"
            | "art0"
            | "art1"
            | "art2"
            | "art3"
            | "opacity+"
            | "opacity-"
            | "blur+"
            | "blur-"
            | "defaults"
            | "custom-color"
            | "enlarge"
            | "freeze"
            | "frame-"
            | "frame+"
            | "art-back"
            | "rating"
            | "updates"
            | "folders"
            | "folder-up"
            | "folder-down"
            | "scan"
            | "connected"
            | "quick"
            | "check"
            | "disarm"
            | "error-next"
            | "error-prev"
            | "error-more"
            | "threads1"
            | "threads2"
            | "threads4"
    ) || ["failure-", "color-", "row", "metric-open", "bar"]
        .iter()
        .any(|p| id.starts_with(p))
}
struct Confirmation {
    action: String,
    armed: Instant,
    count: usize,
}

impl Confirmation {
    fn valid(&self) -> bool {
        self.armed.elapsed() < ms(8000)
    }
    fn matches(&self, id: &str) -> bool {
        self.action == id && self.valid()
    }
    fn warning(&self) -> String {
        match self.action.as_str() {
            "connected" => format!(
                "{} профилей · при смене возможен короткий перерыв",
                self.count
            ),
            "quick" => "до 3 профилей · связь может прерваться".into(),
            _ => format!("{} профилей · связь может прерываться", self.count),
        }
    }
}

fn message_rows(s: &str, columns: usize) -> Vec<String> {
    // Even a zero-width view must consume at least one character per line.
    let columns = columns.max(1);
    let mut rows = Vec::new();
    for line in s.lines() {
        let mut rest = line;
        while let Some((at, _)) = rest.char_indices().nth(columns) {
            let split = rest[..at]
                .rfind(' ')
                .filter(|n| *n > at / 2)
                .map(|n| n.saturating_add(1))
                .unwrap_or(at);
            rows.push(rest[..split].into());
            rest = &rest[split..];
        }
        rows.push(rest.into());
    }
    rows
}

#[test]
fn narrow_message_keeps_complete_unicode_characters() {
    assert_eq!(message_rows("Ёя🙂", 0), ["Ё", "я", "🙂"]);
}

impl Terminal {
    fn offline_notice(&mut self) {
        self.show_error("Открыт режим просмотра. Основное приложение недоступно.\n\nПоказаны сохранённые результаты. Изменять оформление можно. Проверки, смена профиля и системные команды отключены.".into())
    }
    fn show_error(&mut self, s: String) {
        self.message = Some((s, 0));
        self.pending = None;
    }
    fn expire(&mut self) -> bool {
        if self.clear_armed.is_some_and(|t| t.elapsed() >= ms(8000)) {
            self.clear_armed = None;
            return true;
        }
        if self.pending.as_ref().is_some_and(|p| !p.valid()) {
            self.pending = None;
            return true;
        }
        false
    }
    fn pulse(&self) -> Option<usize> {
        let step = self.effect?.elapsed().as_millis() / 40;
        (step < 6).then_some(step as usize)
    }
}
impl App {
    fn terminal_request(&mut self, id: &str) -> Result<()> {
        self.visible = true;
        self.page = Main;
        self.terminal.zoom = false;
        self.terminal.message = None;
        if self.terminal.pending.take().is_some_and(|p| p.matches(id)) {
            self.launch(id);
        } else {
            let mut list = profiles(&self.profile.root);
            if id != "quick" {
                Pool::load(&list).select(&mut list, id);
            }
            ensure!(!list.is_empty(), "нет доступных профилей");
            self.terminal.pending = Some(Confirmation {
                action: id.into(),
                armed: Instant::now(),
                count: list.len(),
            });
        }
        Ok(())
    }

    fn terminal_error(&self, c: &mut Canvas, page: Page, text: &str, offset: usize) {
        let (w, h) = page.size();
        let mini = page == Compact;
        let x = if mini { 18 } else { 34 };
        let cols = if mini { 39 } else { 82 };
        let rows = message_rows(text, cols);
        let capacity = if mini { 7 } else { 17 };
        let begin = offset.min(rows.len().saturating_sub(1));
        let end = begin.saturating_add(capacity).min(rows.len());
        c.text(
            (x, 18, w - 145, 16),
            "[ ! ]  сообщение приложения",
            c.accent,
            true,
            true,
            0,
        );
        c.window_button(w - 106, 7, 38, "min");
        c.window_button(w - 62, 7, 38, "back");
        c.rule(x, 58, w - 2 * x);
        let visible = rows.iter().skip(begin).take(capacity);
        for (y, s) in (75..).step_by(23).zip(visible) {
            c.text((x + 3, y, w - 2 * x - 6, 15), s, 240, true, false, 0);
        }
        c.rule(x, h - 72, w - 2 * x);
        if begin > 0 {
            c.link(x, h - 55, 48, 36, "[←]", "error-prev")
        }
        if end < rows.len() {
            c.link(x + 50, h - 55, 48, 36, "[→]", "error-next")
        }
        if self.terminal.stopped && self.work.is_none() && text.contains("ошибка восстановления")
        {
            c.button(
                (x + 106, h - 55, if mini { 146 } else { 244 }, 36),
                "восстановить",
                "restore-profile",
                0,
            );
        }
        c.primary(w - x - 120, h - 55, 120, 36, "назад", "close")
    }

    fn option_label(&self, selected: bool, label: &str, id: &str) -> String {
        if !selected {
            return label.to_string();
        }
        if self.look.motion && self.terminal.changing == id {
            if let Some(step) = self.terminal.pulse() {
                let (l, r) = [('>', '<'), ('+', '+'), ('*', '*'), ('+', '+'), ('|', '|'), ('[', ']')][step];
                return format!("{l}{label}{r}");
            }
        }
        format!("[{label}]")
    }
    fn draw_clock(c: &mut Canvas, stamp: &str) {
        c.fill(277, 16, 104, 28, 0);
        c.text((279, 20, 100, 14), &stamp[6..], 182, true, false, 0);
    }
    fn has_clock(&self, page: Page) -> bool {
        self.terminal.message.is_none()
            && !self.terminal.zoom
            && matches!(
                page,
                Main | Settings
                    | Updates
                    | Folders
                    | Setup
                    | Support
                    | Service
                    | Monitor
                    | Selection
            )
    }
    fn reveal_step(&self) -> i32 {
        if self.look.motion {
            bar_level(self.reveal.elapsed())
        } else {
            BAR_STEPS
        }
    }
}
