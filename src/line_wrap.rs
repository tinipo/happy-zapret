//! Fit notifications using the font and caption conversion used by Canvas::text.
use super::*;

impl Canvas {
    /// Wrap at word boundaries, retaining the original spelling and whitespace.
    /// A single glyph wider than the whole box still gets its own line.
    pub(crate) fn wrap_text(
        &mut self,
        text: &str,
        width: i32,
        size: i32,
        bold: bool,
    ) -> Vec<String> {
        // bounds() rounds both edges independently. Without an x coordinate the
        // guaranteed physical width is the floor, not the rounded logical width.
        let limit = (f64::from(width.max(0)) * self.scale).floor() as i32;
        let size = self.z(size);
        let old = self.select_type(size, Face::for_text(true, bold));
        let mut lines = Vec::new();
        let mut buffer = Vec::new();
        // Keep each GDI request local, even for an unbroken log or a long URL.
        // Double the probe only when it fitted completely.
        let probe = (limit / size.max(1)).clamp(1, 512) as usize * 3 + 8;
        let mut paragraphs = text.split('\n').peekable();
        while let Some(part) = paragraphs.next() {
            let part = if paragraphs.peek().is_some() {
                part.strip_suffix('\r').unwrap_or(part)
            } else {
                part
            };
            for mut rest in part.split('\r') {
                if rest.is_empty() {
                    lines.push(String::new());
                }
                while !rest.is_empty() {
                    let end = self.line_end(rest, limit, probe, &mut buffer);
                    let (line, next) = rest.split_at(end);
                    lines.push(line.to_owned());
                    rest = next;
                }
            }
        }
        if !old.is_null() {
            // SAFETY: the previous font remains live. This canvas exclusively
            // owns the DC and no other font was selected while measuring.
            unsafe { SelectObject(self.dc, old) };
        }
        lines
    }

    fn line_end(&self, rest: &str, limit: i32, mut probe: usize, buffer: &mut Vec<u16>) -> usize {
        let first = rest.chars().next().map_or(0, char::len_utf8);
        if limit <= 0 {
            return first;
        }
        let mut end = loop {
            let boundary = rest
                .char_indices()
                .nth(probe)
                .map_or(rest.len(), |(i, _)| i);
            let (sample, tail) = rest.split_at(boundary);
            let Some(fit) = self.fit_prefix(sample, limit, buffer) else {
                return first;
            };
            if fit < sample.len() {
                break fit.max(first);
            }
            if tail.is_empty() || probe >= 4096 {
                return boundary;
            }
            probe = (probe * 2).min(4096);
        };
        // Recheck the chosen line in isolation. caption() preserves case in
        // paths and URLs, but wrapping may move the marker to the next line.
        while end > first {
            let (prefix, rest_of_word) = rest.split_at(end);
            if !rest_of_word.starts_with(char::is_whitespace) {
                if let Some((at, space)) = prefix.char_indices().rfind(|(_, ch)| ch.is_whitespace())
                {
                    if !prefix.split_at(at).0.trim().is_empty() {
                        end = at + space.len_utf8();
                    }
                }
            }
            let line = rest.split_at(end).0;
            let fit = self.fit_prefix(line, limit, buffer).unwrap_or(first);
            if fit >= end {
                break;
            }
            end = fit.max(first);
        }
        end
    }

    /// Return a byte offset in the original UTF-8 string, never a partial
    /// surrogate. Only bounded samples, never the entire remainder, reach GDI.
    fn fit_prefix(&self, sample: &str, limit: i32, buffer: &mut Vec<u16>) -> Option<usize> {
        buffer.clear();
        buffer.extend(caption(sample).encode_utf16());
        let count = i32::try_from(buffer.len()).ok()?;
        let mut units = 0;
        let mut extent = SIZE::default();
        // SAFETY: the selected font and DC belong to this canvas. The slice
        // contains count UTF-16 units. Both outputs are writable and the
        // optional array of per-character extents is not requested.
        let ok = unsafe {
            GetTextExtentExPointW(
                self.dc,
                buffer.as_ptr(),
                count,
                limit,
                &mut units,
                null_mut(),
                &mut extent,
            )
        };
        if ok == 0 {
            return None;
        }
        if extent.cx <= limit {
            return Some(sample.len());
        }
        // A lowercase mapping such as İ → i + combining dot can add UTF-16
        // units. Account for such expansions before mapping the fitted count.
        let mut units = usize::try_from(units).ok()?;
        let expands = buffer.len() != sample.encode_utf16().count();
        for (i, ch) in sample.char_indices() {
            let n = if expands {
                ch.to_lowercase().map(char::len_utf16).sum()
            } else {
                ch.len_utf16()
            };
            let Some(left) = units.checked_sub(n) else {
                return Some(i);
            };
            units = left;
        }
        // If a driver reports an inconsistent fit, still make progress.
        sample.char_indices().next_back().map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_lines_fit_the_actual_terminal_fonts_and_keep_every_character() {
        let cases = [
            "Заменить профиль FAKE TLS AUTO ALT12 на GENERAL? Проверить HTTPS.",
            "Проверьте  соединение: YouTube, Discord и Cloudflare. ctrl + alt + L",
            r"C:\Пример\файл без расширения\длинное-название-1234567890.bat",
            "https://example.com/AbCDEFGHIJKLMN0123456789?name=Профиль&id=429",
            "Ёж🙂🇩🇪 🦊 проверка İİİİİİİİİİİİİİİİİİİİİİ",
            "  первый   второй   третий  ",
        ];
        for scale in [0.75, 1., 1.25, 4. / 3., 1.5, 2.] {
            let mut canvas = Canvas::scaled(448, 224, scale);
            for (size, width, bold) in [(15, 275, false), (17, 137, true), (14, 85, false)] {
                assert!(Face::for_text(true, bold) == Face::for_text(false, bold));
                for text in cases {
                    let lines = canvas.wrap_text(text, width, size, bold);
                    assert_eq!(lines.concat(), text);
                    assert!(lines.iter().all(|line| !line.is_empty()));
                    canvas.start();
                    for line in &lines {
                        for x in [1, 2, 17, 18] {
                            canvas.text((x, 20, width, size), line, 255, true, bold, 0);
                        }
                    }
                    assert!(
                        canvas.clipped.is_empty(),
                        "scale={scale}: {:?}",
                        canvas.clipped
                    );
                }
            }
        }
    }

    #[test]
    fn notification_wrapping_keeps_breaks_and_handles_narrow_or_long_input() {
        let mut canvas = Canvas::scaled(448, 224, 1.);
        assert_eq!(canvas.wrap_text("", 200, 15, false), [""]);
        assert_eq!(
            canvas.wrap_text("А\r\n\nБ\rВ\n", 200, 15, false),
            ["А", "", "Б", "В", ""]
        );
        assert_eq!(canvas.wrap_text("Ёя🙂", 0, 15, false), ["Ё", "я", "🙂"]);
        let width = canvas.numeric_width(15, "раз дв");
        assert_eq!(
            canvas.wrap_text("раз два", width, 15, false),
            ["раз ", "два"]
        );
        let long = "Яa".repeat(8192);
        let lines = canvas.wrap_text(&long, 275, 15, true);
        assert!(lines.len() > 100 && lines.len() < long.len() / 4);
        assert_eq!(lines.concat(), long);
        for line in &lines {
            canvas.text((18, 30, 275, 15), line, 255, true, true, 0);
        }
        assert!(canvas.clipped.is_empty());
    }
}
