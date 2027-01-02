//! Optional local support report. This never reads watch.log or service.log:
//! they may contain arbitrary text from subprocesses and file paths.
use super::*;
pub mod game;
use std::sync::atomic::{AtomicBool, Ordering};
const LIMIT: u64 = 512 * 1024;
const FLAG: &str = "support.enabled";
const FILE: &str = "happy-zapret-report.txt";
static ENABLED: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static LOCK: Mutex<()> = Mutex::new(());

// These locks serialize file access only. If a reader panicked, we still
// need to honour requests to disable logging and delete the report.
fn file_guard(lock: &'static Mutex<()>) -> std::sync::MutexGuard<'static, ()> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// Keep tests independent of the installed application's consent and reports.
#[cfg(test)]
pub(super) fn home() -> P {
    static DIR: std::sync::LazyLock<P> =
        std::sync::LazyLock::new(|| env::temp_dir().join(format!("hz-report-test-{}", stamp())));
    DIR.clone()
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}
#[cfg(feature = "terminal")]
pub fn failed() -> bool {
    FAILED.load(Ordering::Relaxed)
}
#[cfg(any(feature = "terminal", test))]
pub fn path() -> P {
    home().join(FILE)
}
pub fn init() {
    // The UI process is the only writer, never an elevated worker.
    if !*FIXED {
        ENABLED.store(read(home().join(FLAG)).trim() == "1", Ordering::Release);
    }
}
fn regular(p: &Path) -> Result<u64> {
    match fs::symlink_metadata(p) {
        Ok(m) => {
            ensure!(
                m.is_file() && m.file_attributes() & 0x400 == 0,
                "необычный файл отчёта"
            );
            Ok(m.len())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e.into()),
    }
}
fn append(dir: &Path, line: &str) -> Result<()> {
    let file = dir.join(FILE);
    let len = regular(&file)?;
    let entry = format!("{}  v{}  {}\r\n", clock(), VERSION, line);
    ensure!(
        entry.len() as u64 <= LIMIT / 2,
        "запись отчёта слишком длинная"
    );
    if len.saturating_add(entry.len() as u64) > LIMIT {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = fs::File::open(&file)?;
        f.seek(SeekFrom::Start(len.saturating_sub(LIMIT / 2)))?;
        let mut tail = Vec::new();
        f.take(LIMIT / 2).read_to_end(&mut tail)?;
        let mut bytes = tail
            .splitn(2, |&b| b == b'\n')
            .nth(1)
            .unwrap_or_default()
            .to_vec();
        bytes.extend(entry.as_bytes());
        atomic(file, bytes)?;
    } else {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?
            .write_all(entry.as_bytes())?;
    }
    Ok(())
}
#[cfg(any(feature = "terminal", test))]
fn consent(dir: &Path, on: bool) -> Result<()> {
    if on {
        append(dir, "начало записи · время местное, задержки в мс")?;
    }
    atomic(dir.join(FLAG), if on { "1" } else { "0" })
}
#[cfg(any(feature = "terminal", test))]
pub fn set(on: bool) -> Result<()> {
    if on {
        let _lock = file_guard(&LOCK);
        consent(&home(), true)?;
        ENABLED.store(true, Ordering::Release);
        FAILED.store(false, Ordering::Relaxed);
        Ok(())
    } else {
        disable(false)
    }
}
#[cfg(any(feature = "terminal", test))]
fn disable(clear_file: bool) -> Result<()> {
    // Same order as poll(): the console lock always precedes the report lock.
    let _reader = game::reader_guard();
    let _lock = file_guard(&LOCK);
    ENABLED.store(false, Ordering::Release);
    let flag = consent(&home(), false);
    let stop = game::remove_cursor();
    let clear = if clear_file { remove_report() } else { Ok(()) };
    flag?;
    stop?;
    clear?;
    FAILED.store(false, Ordering::Relaxed);
    Ok(())
}
#[cfg(feature = "terminal")]
pub fn clear() -> Result<()> {
    disable(true)
}
#[cfg(any(feature = "terminal", test))]
fn remove_report() -> Result<()> {
    regular(&path())?;
    match fs::remove_file(path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
#[cfg(any(feature = "terminal", test))]
fn export(src: &Path, dest: &Path) -> Result<()> {
    let size = regular(src)?;
    ensure!((1..=LIMIT).contains(&size), "нет сохранённых событий");
    let bytes = net::read_asset(fs::File::open(src)?, Some(size), LIMIT)
        .context("Отчёт изменился во время копирования")?;
    let mut out = fs::File::create_new(dest)?;
    if let Err(e) = out.write_all(&bytes) {
        drop(out);
        let _ = fs::remove_file(dest);
        return Err(e.into());
    }
    Ok(())
}
#[cfg(feature = "terminal")]
pub fn save_copy() -> Result<String> {
    let _lock = file_guard(&LOCK);
    let name = format!("happy-zapret-report-{}.txt", stamp() / 1_000_000);
    #[cfg(test)]
    let dest = home();
    #[cfg(not(test))]
    let dest = known(&FOLDERID_Downloads).context("Недоступна папка загрузок")?;
    export(&path(), &dest.join(&name))?;
    Ok(name)
}
fn write(line: &str) {
    if !enabled() {
        return;
    }
    let _lock = file_guard(&LOCK);
    if enabled() && append(&home(), line).is_err() {
        FAILED.store(true, Ordering::Relaxed);
    }
}
pub fn event(label: &'static str) {
    write(label)
}
fn profile(name: &str) -> &str {
    let id = short(name);
    if id.len() <= 40 && profile_id(id) {
        id
    } else {
        "—"
    }
}
pub fn state(cfg: search::Settings, current: &Profile, paused: usize, tray: Option<usize>) {
    if !enabled() {
        return;
    }
    let mode = if !cfg.enabled {
        "выкл"
    } else if cfg.auto {
        "авто"
    } else {
        "вручную"
    };
    let running = match active(&current.root) {
        Ok(None) => "остановлен",
        Ok(Some(pid)) if isolate::managed(pid) => "управляемый",
        Ok(Some(_)) => "нет изоляции",
        Err(_) => "конфликт или нет доступа",
    };
    let tray = match tray {
        Some(1) => "таймер выкл",
        Some(2) => "таймер и горячая клавиша",
        Some(3) => "таймер автозамены",
        Some(4) => "ожидание горячей клавиши",
        Some(_) => "статус недоступен",
        None => "нет ответа",
    };
    write(&format!(
        "профиль={} ({running}), мониторинг={mode}, ×{}, пауза={paused}, трей={tray}",
        profile(&current.alt),
        cfg.width
    ));
}
pub fn job(job: &str) {
    if !enabled() {
        return;
    }
    let kind = match job {
        "startup" => "вход в Windows",
        "check" | "current" => "проверка профиля",
        "watch" => "мониторинг",
        "accept" => "подтверждение замены",
        "scan" => "полный подбор",
        "connected" => "подбор с подключением",
        "quick" => "быстрый подбор",
        "restart" => "перезапуск",
        "resume" => "возобновление",
        s if s.starts_with("pause") => "пауза",
        s if profile_id(s) => "ручной выбор",
        _ => "другая операция",
    };
    write(&format!("начало · {kind}"));
}
pub fn candidate(name: &str, auto: bool) {
    if enabled() {
        write(&format!(
            "{} · {}",
            if auto {
                "автозамена"
            } else {
                "предложение на 8,5 с"
            },
            profile(name)
        ))
    }
}
pub fn samples(label: &'static str, name: &str, s: &Series) {
    if !enabled() {
        return;
    }
    let mut text = format!("{label} · {}", profile(name));
    for (key, values) in [
        "youtube",
        "discord",
        "cloudflare",
        "googlevideo",
        "discord-cdn",
        "discord-gateway",
        "discord-updates",
        "youtube-short",
        "google",
        "gstatic",
        "cloudflare-web",
        "cloudflare-cdn",
    ]
    .iter()
    .zip(s)
    {
        if values.is_empty() {
            continue;
        }
        let ok = values.iter().filter(|v| **v >= 0).count();
        let median = med(values);
        let delay = if median < 0 {
            "ошибка".to_owned()
        } else {
            format!("{median}мс")
        };
        text.push_str(&format!(" {key}={delay}({ok}/{})", values.len()));
    }
    if s[0].len() > 1 {
        let stats = ProfileStats::new(s);
        for (key, lane) in ["yt", "dc", "cf"].iter().zip(&stats.lanes) {
            text.push_str(&format!(
                " {key}_p95={} {key}_jitter={}",
                lane.p95, lane.jitter
            ));
        }
    }
    write(&text)
}
pub fn toast(shown: bool, our_focus: bool, changed: bool) {
    if enabled() {
        write(&format!(
            "уведомление · показ={} фокус_приложения={} смена_фокуса={}",
            shown as u8, our_focus as u8, changed as u8
        ))
    }
}
pub fn outcome(job: &str, ok: bool, elapsed: Duration) {
    if enabled() {
        let context = match job {
            "watch" => "мониторинг",
            "accept" => "горячая клавиша",
            _ => "операция",
        };
        write(&format!(
            "{context} · {} · {} мс",
            if ok { "готово" } else { "сбой" },
            elapsed.as_millis()
        ))
    }
}
// Only export a known category, never an exception string or a request URL.
fn reason(text: &str) -> &'static str {
    let text = text.to_lowercase();
    for (part, kind) in [
        ("ошибка восстановления", "не удалось вернуть профиль"),
        (
            "требует исправной установки",
            "установка повреждена или не завершена",
        ),
        ("проверьте папку zapret", "нет профиля или папки zapret"),
        (
            "без результата",
            "задача Windows завершилась без результата",
        ),
        (
            "не поддерживает фоновую",
            "профиль не поддерживает фоновую замену",
        ),
        ("требует ручного запуска", "профиль требует ручного запуска"),
        ("сеть недоступна", "сеть недоступна"),
        ("отменён", "отмена"),
        ("истекло время", "тайм-аут"),
        ("порт", "занят порт или ошибка порта"),
        ("задач", "задача Windows"),
        ("изоляци", "нет изоляции"),
        ("другая копия", "другая копия zapret"),
        ("запущен другой", "конфликт процессов"),
        ("измен", "изменился профиль или настройки"),
        ("остановлен", "профиль остановлен"),
        ("не запущен", "сбой запуска кандидата"),
        ("запуска", "ошибка запуска"),
        ("нет актуальной", "предложение истекло или профиль сменился"),
        ("недоступен", "недоступно"),
        ("перепроверку", "не прошёл повторную проверку"),
        ("после переключения", "ошибка после переключения"),
    ] {
        if text.contains(part) {
            return kind;
        }
    }
    "прочая ошибка"
}
pub fn failure(details: &str) {
    if enabled() {
        write(&format!("ошибка · {}", reason(details)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_consent_rotation_and_export() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-report-{}", stamp()));
        fs::create_dir(&dir)?;
        let file = dir.join(FILE);
        assert!(read(dir.join(FLAG)).is_empty() && !file.exists());
        consent(&dir, true)?;
        assert_eq!(read(dir.join(FLAG)), "1");
        fs::write(&file, "старые события\r\n".repeat(22000))?;
        append(&dir, "проверка Discord")?;
        assert!(regular(&file)? <= LIMIT);
        let text = fs::read_to_string(&file)?;
        assert!(!text.starts_with('�') && text.ends_with("проверка Discord\r\n"));
        consent(&dir, false)?;
        assert_eq!(read(dir.join(FLAG)), "0");
        let copy = dir.join("copy.txt");
        export(&file, &copy)?;
        assert!(export(&file, &copy).is_err());
        assert_eq!(read(&copy), text);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
    #[test]
    fn report_rejects_sensitive_input() {
        assert_eq!(
            profile("general (FAKE TLS AUTO ALT3)"),
            "FAKE TLS AUTO ALT3"
        );
        for input in [
            "ALT1\nprivate",
            r"C:\Users\private",
            "https://example.com",
            "192.0.2.1",
            "ALT100 error",
        ] {
            assert_eq!(profile(input), "—");
            assert_eq!(reason(input), "прочая ошибка");
        }
        assert_eq!(
            reason("ошибка восстановления · C:\\private"),
            "не удалось вернуть профиль"
        );
    }
}
