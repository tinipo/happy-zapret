// Fit text against the actual selected font and rounded Win32 pixel bounds.
// The 448 × 224 window and the right-hand ASCII slot never need to move.
impl App {
    fn toast_page(&mut self, id: &str) -> bool {
        if !self.terminal.enabled || !self.toast {
            return false;
        }
        let page = &mut self.terminal.toast_fx.page;
        match id {
            "toast-next" => *page = page.saturating_add(1),
            "toast-prev" => *page = page.saturating_sub(1),
            _ => return false,
        }
        // Reading a long failure should not steal focus or close it on the next tick.
        if let Some(end) = &mut self.until {
            *end = (*end).max(Instant::now() + ms(12000));
        }
        self.revision = self.revision.wrapping_add(1);
        true
    }

    fn long_toast(&self, c: &mut Canvas, body: &str) {
        const ROWS: usize = 6;
        c.fill(12, 45, 424, 158, 0);
        let rows = c.wrap_text(body, 412, 15, false);
        let pages = rows.len().div_ceil(ROWS).max(1);
        let page = self.terminal.toast_fx.page.min(pages - 1);
        for (i, s) in rows.iter().skip(ROWS * page).take(ROWS).enumerate() {
            c.text(
                (18, 46 + i as i32 * 21, 412, 15),
                s.trim_end(),
                if i == 0 { c.accent } else { 236 },
                true,
                false,
                0,
            );
        }
        // Suppress art-only repaints while text occupies the art slot.
        c.expanded_toast = true;
        if pages > 1 {
            c.text(
                (100, 177, 248, 14),
                &format!("{} / {}", page + 1, pages),
                c.accent,
                true,
                true,
                1,
            );
            if page > 0 {
                c.link(18, 173, 81, 28, "[ << ]", "toast-prev");
            }
            if page + 1 < pages {
                c.link(349, 173, 81, 28, "[ >> ]", "toast-next");
            }
        }
    }

    fn toast_footer(&self, c: &mut Canvas, name: &str, tg: &str, desc: &str) {
        let proxy = c.wrap_text(tg, 412, 13, false);
        let mut size = 16;
        let mut lines = c.wrap_text(desc, 412, size, true);
        if lines.len() > 1 {
            size = 14;
            lines = c.wrap_text(desc, 412, size, true);
        }
        if lines.len() > 1 {
            // Prefer a whole cause on the second line to a single dangling word.
            if let Some((result, reason)) = desc.split_once(" · ") {
                if c.wrap_text(result, 412, 14, true).len() == 1
                    && c.wrap_text(reason, 412, 14, true).len() == 1
                {
                    lines = vec![result.into(), reason.into()];
                }
            }
        }
        if proxy.len() > 1 || lines.len() > 2 || c.wrap_text(name, 279, 20, true).len() > 1 {
            self.long_toast(c, &format!("{name}\n{desc}\n{tg}"));
        } else {
            c.text((18, 46, 279, 20), name, 255, true, true, 0);
            let two = lines.len() > 1;
            c.text((18, 151, 412, 13), tg, 207, true, false, 0);
            for (i, line) in lines.iter().enumerate() {
                let y = if two { 167 + i as i32 * 17 } else { 175 };
                c.text((18, y, 412, size), line.trim(), 255, true, true, 0);
            }
        }
        self.paint_meter(c, Toast);
    }

    fn toast_notice(&self, c: &mut Canvas, title: &str, line: &str, hint: &str) {
        let fx = &self.terminal.toast_fx;
        let switched = fx.previous.as_deref();
        let body = switched.map_or_else(|| line.to_owned(), |old| format!("{old} >>> {line}"));
        let hint_rows = c.wrap_text(hint, 412, 15, true);
        let title_size = if c.wrap_text(title, 277, 19, true).len() == 1 {
            19
        } else {
            16
        };
        let profile = line
            .split_once('\n')
            .filter(|_| title == "проблемы с сетью");
        let body_rows = c.wrap_text(&body, 275, 16, false);
        let fits = if let Some((label, new)) = profile {
            c.wrap_text(label, 275, 15, false).len() == 1
                && c.wrap_text(new, 275, 18, true).len() == 1
        } else if let Some(old) = switched {
            c.wrap_text(old, 275, 16, false).len() == 1
                && c.wrap_text(&format!(">>> {line}"), 275, 16, true).len() == 1
        } else {
            body_rows.len() <= 3
        };
        if !fits || c.wrap_text(title, 277, title_size, true).len() > 1 || hint_rows.len() > 2 {
            self.long_toast(c, &format!("{title}\n{body}\n{hint}"));
            return;
        }
        c.text(
            (
                18,
                if body_rows.len() > 2 { 52 } else { 62 },
                277,
                title_size,
            ),
            title,
            255,
            true,
            true,
            0,
        );
        if let Some((label, new)) = profile {
            c.text((18, 93, 275, 15), label, 211, true, false, 0);
            c.text((18, 119, 275, 18), new, c.accent, true, true, 0);
        } else if let Some(old) = switched {
            // Reserve all three arrows from frame one. The new name never jumps.
            let arrows = if self.look.motion {
                &">>>"[..fx.frame.arrows]
            } else {
                ">>>"
            };
            let one_line = c.wrap_text(&body, 270, 18, true).len() == 1;
            let size = if one_line { 18 } else { 16 };
            let y = if one_line { 105 } else { 93 };
            c.text((18, y, 275, size), old, 211, true, false, 0);
            let (x, y) = if one_line {
                (18 + c.numeric_width(size, &format!("{old} ")), y)
            } else {
                (18, 120)
            };
            let offset = c.numeric_width(size, ">>> ");
            c.text((x, y, offset, size), arrows, c.accent, true, true, 0);
            c.text(
                (x + offset, y, 294 - x - offset, size),
                line,
                c.accent,
                true,
                true,
                0,
            );
        } else {
            let y = match body_rows.len() {
                1 => 105,
                2 => 94,
                _ => 83,
            };
            for (i, s) in body_rows.iter().enumerate() {
                c.text(
                    (18, y + i as i32 * 23, 275, 16),
                    s.trim_end(),
                    233,
                    true,
                    false,
                    0,
                );
            }
        }
        c.rule(18, 165, 412);
        for (i, s) in hint_rows.iter().enumerate() {
            let y = if hint_rows.len() == 1 {
                178
            } else {
                170 + i as i32 * 21
            };
            let hotkey = "ctrl + alt + L";
            if let Some(rest) = s.strip_prefix(hotkey) {
                let w = c.numeric_width(15, hotkey);
                c.text((18, y, w + 1, 15), hotkey, c.accent, true, true, 0);
                c.text(
                    (18 + w, y, 414 - w, 15),
                    rest.trim_end(),
                    234,
                    true,
                    true,
                    0,
                );
            } else {
                c.text((18, y, 412, 15), s.trim_end(), 234, true, true, 0);
            }
        }
    }
}
