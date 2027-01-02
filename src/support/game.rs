//! Read only new Source 2 console output after explicit opt-in.
//! Persist an offset, never the source lines. All output fields are rebuilt
//! from fixed labels and bounded numbers. No automatic profile decisions.
use super::*;
use std::io::{Read, Seek, SeekFrom};
const WINDOW: u128 = 4 * 60 * 60 * 1000;
const LIMIT_BYTES: u64 = 1024 * 1024;
static READER: Mutex<()> = Mutex::new(());
pub(super) fn reader_guard() -> std::sync::MutexGuard<'static, ()> {
    file_guard(&READER)
}

fn cursor() -> P {
    home().join("cs2-session.txt")
}
#[cfg(any(feature = "terminal", not(test)))]
fn steam() -> Result<P> {
    Ok(known(&FOLDERID_ProgramFilesX86)?.join("Steam"))
}
#[cfg(not(test))]
fn console() -> Result<P> {
    Ok(steam()?.join(r"steamapps\common\Counter-Strike Global Offensive\game\csgo\console.log"))
}
#[cfg(test)]
fn console() -> Result<P> {
    Ok(home().join("console.log"))
}
fn now() -> u128 {
    stamp() / 1_000_000
}

fn session() -> Option<(u128, u64)> {
    let s = read(cursor());
    let (time, pos) = s.trim().split_once(' ')?;
    let time = time.parse::<u128>().ok()?;
    (now().checked_sub(time)? < WINDOW).then_some((time, pos.parse().ok()?))
}
#[cfg(feature = "terminal")]
pub fn active() -> bool {
    enabled() && session().is_some()
}
#[cfg(feature = "terminal")]
pub fn start() -> Result<()> {
    let _guard = reader_guard();
    ensure!(enabled() && !*FIXED, "сначала включите запись отчёта");
    ensure!(
        processes("cs2.exe").is_empty(),
        "для нового журнала сначала закройте cs2"
    );
    let log = console()?;
    let launcher = steam()?.join("steam.exe");
    ensure!(
        log.parent().is_some_and(Path::is_dir),
        "cs2 не найдена в основной библиотеке steam"
    );
    let size = regular(&log)?;
    atomic(cursor(), format!("{} {size}", now()))?;
    let result = Command::new(launcher)
        .args(["-applaunch", "730", "-condebug"])
        .spawn();
    if result.is_err() {
        let _ = fs::remove_file(cursor());
    }
    result.context("не удалось открыть steam")?;
    event("cs2 · запрос запуска с -condebug · время записи по чтению журнала");
    Ok(())
}
#[cfg(feature = "terminal")]
pub fn stop() -> Result<()> {
    let _guard = reader_guard();
    if remove_cursor()? {
        event("cs2 · чтение остановлено");
    }
    Ok(())
}
#[cfg(any(feature = "terminal", test))]
pub(super) fn remove_cursor() -> Result<bool> {
    match fs::remove_file(cursor()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

// Require a known channel, or the bare numeric summary some builds emit.
// Ignore chat, usernames, IPs, free text, unknown units and non-finite numbers.
fn message(s: &str) -> Option<&str> {
    let s = s.trim();
    for channel in ["[Client]", "[Networking]", "[NetSteamConn]"] {
        if let Some((pre, line)) = s.split_once(channel) {
            if pre.len() <= 40
                && pre
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b" /:-.[]\t".contains(&b))
            {
                return Some(line.trim());
            }
            return None;
        }
    }
    let line = s.trim_start_matches(|c: char| c.is_ascii_digit() || " /:-.\t".contains(c));
    Some(
        line.strip_prefix("Client: ")
            .or_else(|| line.strip_prefix("Networking: "))
            .unwrap_or(line)
            .trim(),
    )
}
fn number(s: &str, max: f64) -> Option<f64> {
    if s.is_empty() || s.len() > 12 || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let n = s.parse::<f64>().ok()?;
    (0.0..=max).contains(&n).then_some(n)
}
fn numeric(line: &str, key: &str, suffix: &str, max: f64) -> Option<f64> {
    let value = line
        .split_once(key)?
        .1
        .trim_start()
        .split_ascii_whitespace()
        .next()?;
    number(value.strip_suffix(suffix)?, max)
}
fn extract(line: &str) -> Option<String> {
    let s = message(line)?;
    if s.starts_with("Source2 engine networking summary") {
        let secs = s.split_ascii_whitespace().find_map(|x| number(x, 86400.))?;
        return Some(format!("сводка · длительность={secs}с"));
    }
    if s.starts_with("UPSTREAM (client->server)") {
        return Some("к серверу".into());
    }
    if s.starts_with("DOWNSTREAM (server->client)") {
        return Some("от сервера".into());
    }
    if s.starts_with("Summary of connection") {
        return Some("статистика соединения".into());
    }
    if s.starts_with("Ping:") {
        let ping = numeric(s, "Ping:", "ms", 60000.)?;
        let mut out = format!("пинг={ping}мс");
        if let Some(peak) = numeric(s, "Max latency variance:", "ms", 60000.) {
            out.push_str(&format!(" макс_разброс={peak}мс"));
        }
        return Some(out);
    }
    if s.starts_with("Quality:") {
        let loss = numeric(s, "Dropped:", "%", 100.)?;
        return Some(format!("потери={loss}%"));
    }
    if s.starts_with("client ") && s.contains("high packet loss detected flow ") {
        let dir = if s.contains("flow incoming:") {
            "входящий"
        } else if s.contains("flow outgoing:") {
            "исходящий"
        } else {
            return None;
        };
        let loss = numeric(s, "dropped (", "%)", 100.)?;
        return Some(format!("скачок потерь · {dir}={loss}%"));
    }
    let (key, values) = s.split_once(':')?;
    let key = key.trim_end_matches(['.', ' ', '\t']);
    if matches!(key, "Missed" | "Misdelivered lifetime") {
        let fields: Vec<_> = values.split_ascii_whitespace().collect();
        let mut result = String::from(if key == "Missed" {
            "пропуски тиков"
        } else {
            "нарушения доставки"
        });
        let pct = |i: usize| number(fields.get(i)?.strip_prefix('(')?.strip_suffix("%)")?, 100.);
        result.push_str(&format!("={}%", pct(1)?));
        for (i, word) in fields.iter().enumerate() {
            let label = match *word {
                "dropped" => "потеряно",
                "late" => "опоздало",
                "non-network" => "вне_сети",
                _ => continue,
            };
            result.push_str(&format!(" {label}={}%", pct(i.checked_sub(1)?)?));
        }
        return Some(result);
    }
    let (name, unit, max) = match key {
        "Network ping (ms)" => ("пинг", "мс", 60000.),
        "Jitter (ms)" => ("джиттер", "мс", 60000.),
        "Jitter, 1-sec max (ms)" => ("секундный максимум джиттера", "мс", 60000.),
        "Misdelivery rate" => ("нарушения доставки", "%", 100.),
        _ => return None,
    };
    let mut result = String::from(name);
    for field in values.split_ascii_whitespace() {
        let Some((p, v)) = field.split_once(':') else {
            continue;
        };
        if !matches!(p, "P5" | "P50" | "P95" | "P99") {
            continue;
        }
        let v = number(
            if unit == "%" {
                v.strip_suffix('%')?
            } else {
                v.strip_suffix("ms").unwrap_or(v)
            },
            max,
        )?;
        result.push_str(&format!(" {p}={v}{unit}"));
    }
    (result.len() > name.len()).then_some(result)
}

fn collect(log: &Path, mut pos: u64, mut emit: impl FnMut(&str)) -> Result<u64> {
    let len = regular(log)?;
    if len == 0 || len == pos {
        return Ok(len);
    }
    if len < pos {
        pos = 0;
    }
    let mut f = fs::File::open(log)?;
    let skipped = len.saturating_sub(pos) > LIMIT_BYTES;
    if skipped {
        pos = len.saturating_sub(LIMIT_BYTES);
        emit("пропуск · более 1 МиБ новых строк");
    }
    f.seek(SeekFrom::Start(pos))?;
    let mut buf = Vec::new();
    f.take(len.saturating_sub(pos)).read_to_end(&mut buf)?;
    let mut count = 0usize;
    for (index, bytes) in buf.split_inclusive(|b| *b == b'\n').enumerate() {
        if !bytes.ends_with(b"\n") {
            break;
        }
        pos = pos
            .checked_add(bytes.len() as u64)
            .context("Неверная позиция журнала")?;
        // A byte limit can split a line, so its tail is not a trusted event.
        if bytes.len() > 1024 || (skipped && index == 0) {
            continue;
        }
        if let Some(msg) = std::str::from_utf8(bytes).ok().and_then(extract) {
            if count < 100 {
                emit(&msg);
            }
            count = count.saturating_add(1);
        }
    }
    if count > 100 {
        emit("лимит · более 100 событий за интервал");
    }
    Ok(pos)
}
pub fn poll() {
    if !enabled() || *FIXED {
        return;
    }
    let _guard = reader_guard();
    if !enabled() {
        return;
    }
    let Some((time, pos)) = session() else {
        return;
    };
    match console().and_then(|path| collect(&path, pos, |s| write(&format!("cs2 · {s}")))) {
        Ok(next) if next != pos => {
            if pos == 0 {
                event("cs2 · получены строки журнала");
            }
            if atomic(cursor(), format!("{time} {next}")).is_err() {
                event("cs2 · ошибка позиции");
            }
        }
        Err(_) => event("cs2 · журнал недоступен"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_fields_and_privacy() {
        for (line,expected) in [
            ("[Client] Source2 engine networking summary. 800 seconds.","сводка · длительность=800с"),
            ("[Client] Network ping (ms) . . : P5:20 P50:24 P95:60","пинг P5=20мс P50=24мс P95=60мс"),
            ("[Client] Jitter, 1-sec max (ms): P50:1 P95:18","секундный максимум джиттера P50=1мс P95=18мс"),
            ("01/01 13:15:04 [Networking] Ping:38ms   Max latency variance: 8.7ms","пинг=38мс макс_разброс=8.7мс"),
            ("[Networking] Quality: 98% (Dropped:2.00% WeirdSeq:0.00%)","потери=2%"),
            ("[Client] Missed. . . : 12 (1.2%) 5 (0.5%) dropped 4 (0.4%) late 3 (0.3%) non-network","пропуски тиков=1.2% потеряно=0.5% опоздало=0.4% вне_сети=0.3%"),
        ]{assert_eq!(extract(line).as_deref(),Some(expected));}
        for line in [
            "[Chat] user [Client] Jitter (ms): P95:1",
            "[Networking] Ping:192.0.2.1ms",
            "[Client] Jitter (ms): P50:NaN",
            "[Networking] Quality: (Dropped:109% other",
            "user: text",
        ] {
            assert!(extract(line).is_none());
        }
    }
    #[test]
    #[ignore = "run alone with temporary report and simulated console"]
    fn game_report_session() -> Result<()> {
        fs::create_dir_all(home())?;
        set(true)?;
        fs::write(console()?, "[Chat] private\n[Networking] Ping:83ms\n")?;
        poll();
        assert!(!read(path()).contains("пинг"));
        atomic(cursor(), format!("{} 0", now() - WINDOW - 1))?;
        poll();
        assert!(!read(path()).contains("пинг"));
        atomic(cursor(), format!("{} 0", now()))?;
        poll();
        poll();
        assert_eq!(read(path()).matches("пинг=83мс").count(), 1);
        assert!(!read(path()).contains("private"));
        set(false)?;
        assert!(!cursor().exists());
        assert!(console()?.exists());
        fs::remove_dir_all(home())?;
        Ok(())
    }

    #[test]
    fn incremental_session_and_rotation() -> Result<()> {
        let p = env::temp_dir().join(format!("hz-game-{}", stamp()));
        fs::write(&p, "[Networking] Ping:99ms\n")?;
        let pos = regular(&p)?;
        let mut out = Vec::new();
        let mut emit = |s: &str| out.push(s.to_string());
        let mut f = fs::OpenOptions::new().append(true).open(&p)?;
        write!(
            f,
            "[Networking] Summary of connection [192.0.2.1 private]\r\n[Client] Jitter (ms): P50:1"
        )?;
        let pos = collect(&p, pos, &mut emit)?;
        writeln!(f, " P99:18")?;
        drop(f);
        let pos = collect(&p, pos, &mut emit)?;
        assert_eq!(pos, collect(&p, pos, &mut emit)?);
        fs::write(&p, "")?;
        let pos = collect(&p, pos, &mut emit)?;
        assert_eq!(pos, 0);
        fs::write(&p, "Ping:72ms\n")?;
        collect(&p, pos, &mut emit)?;
        assert_eq!(
            out,
            [
                "статистика соединения",
                "джиттер P50=1мс P99=18мс",
                "пинг=72мс"
            ]
        );
        fs::remove_file(p)?;
        Ok(())
    }
}
