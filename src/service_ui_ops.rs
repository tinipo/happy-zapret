//! Fixed commands for the service page. Never run the interactive batch menu.
use super::*;
use sha2::{Digest, Sha256};

const GAME: &str = "utils/game_filter.enabled";
const WS: &str = "utils/youtube_ws.enabled";
const PRIOR: &str = "previous-settings.txt";
const RECEIPT: &str = "service-ui-result.txt";
const DEFAULT_PORTS: &str = "1024-65535";

#[derive(Default)]
pub(super) struct Settings {
    pub game: String,
    pub ws: String,
    pub ip: String,
    pub undo: bool,
    pub hosts_undo: bool,
    pub state: String,
}

fn valid_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ports(s: &str) -> bool {
    let parse = |x: &str| {
        (!x.starts_with('0') && x.bytes().all(|b| b.is_ascii_digit()))
            .then(|| x.parse::<u16>().ok())
            .flatten()
    };
    s.split(',').all(|item| {
        let (lo, hi) = item.split_once('-').unwrap_or((item, item));
        matches!((parse(lo),parse(hi)), (Some(a),Some(b)) if a<=b)
    })
}

fn game_file(input: &str) -> (String, String, String) {
    let mut mode = String::from("disabled");
    let (mut tcp, mut udp) = (DEFAULT_PORTS.into(), DEFAULT_PORTS.into());
    for line in input.to_ascii_lowercase().lines() {
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        match (key, value) {
            ("mode", "tcp" | "udp" | "all" | "disabled") => mode = value.into(),
            ("tcp" | "udp" | "all", "") => mode = key.into(),
            ("tcp" | "udp", s) => {
                let s = s.replace(' ', "");
                if ports(&s) {
                    if key == "tcp" {
                        tcp = s
                    } else {
                        udp = s
                    }
                }
            }
            _ => {}
        }
    }
    (mode, tcp, udp)
}

fn state(root: &Path) -> Result<String> {
    safe(root)?;
    let mut h = Sha256::new();
    h.update(root.as_os_str().as_encoded_bytes());
    for name in [
        GAME,
        WS,
        "lists/ipset-all.txt",
        "lists/ipset-all.txt.backup",
        "service.bat",
    ] {
        h.update(name);
        let path = root.join(name);
        if path.try_exists()? {
            safe(&path)?;
            let bytes = net::read_asset(fs::File::open(path)?, None, 16 * 1024 * 1024)?;
            h.update(Sha256::digest(bytes));
        } else {
            h.update([0]);
        }
    }
    Ok(format!("{:x}", h.finalize()))
}

fn prior_note(root: &Path) -> Result<Option<String>> {
    let note = root.parent().context("Нет копии")?.join(PRIOR);
    if !note.try_exists()? {
        return Ok(None);
    }
    safe(&note)?;
    let bytes = net::read_asset(fs::File::open(note)?, None, 4096)?;
    Ok(Some(String::from_utf8(bytes)?))
}

// Keep the old on-disk settings hash, but bind UI approval to the undo target too.
fn review_state(root: &Path) -> Result<(String, String)> {
    let settings = state(root)?;
    let review = match prior_note(root)? {
        Some(note) => format!("{:x}", Sha256::digest(format!("{settings}\n{note}"))),
        None => settings.clone(),
    };
    Ok((settings, review))
}

fn prior_in(root: &Path, base: &Path) -> Result<P> {
    let text = prior_note(root)?.context("Нет копии")?;
    let (key, folder) = text.split_once('\n').context("Нет копии")?;
    let old = if folder == "original" {
        base.join("zapret")
    } else {
        let n = folder.strip_prefix("build-").context("Неизвестная копия")?;
        ensure!(
            n.len() == 32 && n.bytes().all(|c| c.is_ascii_hexdigit()),
            "Неизвестная копия"
        );
        let dir = base.join(folder);
        safe(&dir)?;
        ensure!(
            read(dir.join(".managed")) == "rust",
            "Копия не принадлежит приложению"
        );
        dir.join("zapret")
    };
    ensure!(
        !same(&old, root) && state(&old)? == key,
        "Предыдущая копия изменилась"
    );
    Ok(old)
}

// Defaults apply to missing files only. A read failure must never appear
// as a selected mode, or silently replace a user's custom port ranges.
fn filter_text(root: &Path, name: &str) -> Result<Option<String>> {
    let path = root.join(name);
    safe(root)?;
    let meta = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    safe(&path)?;
    ensure!(meta.is_file(), "Проверьте файл {name}");
    let raw = net::read_asset(fs::File::open(&path)?, Some(meta.len()), 64 * 1024)?;
    Ok(Some(
        std::str::from_utf8(&raw)?
            .trim_start_matches('\u{feff}')
            .to_owned(),
    ))
}

fn game_settings(root: &Path) -> Result<(String, String, String)> {
    Ok(game_file(&filter_text(root, GAME)?.unwrap_or_default()))
}

fn ws_mode(root: &Path) -> Result<String> {
    let Some(text) = filter_text(root, WS)? else {
        return Ok("ws-disorder".to_owned());
    };
    Ok(text
        .lines()
        .filter_map(|s| s.strip_prefix("mode="))
        .next_back()
        .filter(|s| matches!(*s, "disabled" | "ws-fake" | "ws-disorder" | "ws-disorder2"))
        .unwrap_or("disabled")
        .into())
}
pub(super) fn inspect(root: &Path) -> Settings {
    let game = game_settings(root);
    let ws = ws_mode(root);
    let editable = game.is_ok() && ws.is_ok() && version(root) == "2.0.0";
    let state = if editable {
        review_state(root).map(|(_, key)| key).unwrap_or_default()
    } else {
        String::new()
    };
    Settings {
        game: game.map(|g| g.0).unwrap_or_default(),
        ws: ws.unwrap_or_default(),
        ip: service_lists::status(root),
        undo: !state.is_empty() && prior_in(root, &vault()).is_ok(),
        hosts_undo: hosts_review::can_undo(),
        state,
    }
}

fn allowed(op: &str) -> bool {
    matches!(
        op,
        "game-disabled"
            | "game-all"
            | "game-tcp"
            | "game-udp"
            | "yt-disabled"
            | "yt-ws-fake"
            | "yt-ws-disorder"
            | "yt-ws-disorder2"
            | "ip-list"
            | "ip-none"
            | "ip-any"
            | "ip-update"
            | "previous"
            | "hosts"
            | "hosts-undo"
    )
}

fn unchanged(op: &str, root: &Path) -> bool {
    if let Some(mode) = op.strip_prefix("game-") {
        return game_settings(root).is_ok_and(|settings| settings.0 == mode);
    }
    if let Some(mode) = op.strip_prefix("yt-") {
        return ws_mode(root).is_ok_and(|value| value == mode);
    }
    match op {
        "ip-list" => service_lists::status(root).starts_with("по списку"),
        "ip-none" => service_lists::status(root) == "выключен",
        "ip-any" => service_lists::status(root) == "все адреса",
        _ => false,
    }
}

fn running_identity(root: &Path) -> Result<Option<String>> {
    let Some(pid) = active(root)? else {
        return Ok(None);
    };
    let id = isolate::identity(pid)?;
    ensure!(
        isolate::managed(pid) || read(vault().join("started.pid")) == id,
        "Профиль запущен вне приложения. Остановите его вручную перед сменой фильтров."
    );
    Ok(Some(id))
}

fn change(op: &str, key: &str, digest: &str) -> Result<String> {
    ensure!(
        allowed(op) && valid_key(key) && valid_key(digest),
        "Недопустимая команда"
    );
    cancelled()?;
    match op {
        "hosts" => return hosts_review::apply(digest),
        "hosts-undo" => return hosts_review::undo(),
        _ => {}
    }
    let mut p = Profile::load()?;
    p.detect()?;
    let old = p.root.clone();
    game_settings(&old)?;
    ws_mode(&old)?;
    let (saved_key, reviewed_key) = review_state(&old)?;
    ensure!(
        version(&old) == "2.0.0" && reviewed_key == key,
        "Настройки изменились. Откройте сервис заново"
    );
    let dir = old.parent().context("Нет папки zapret")?;
    if unchanged(op, &old) {
        return Ok("Этот режим уже выбран · изменений нет".into());
    }
    let initial = running_identity(&old)?;
    let folder = if dir == vault() {
        "original"
    } else {
        ensure!(
            dir.parent() == Some(vault().as_path()) && read(dir.join(".managed")) == "rust",
            "Неизвестная копия"
        );
        dir.file_name()
            .and_then(|n| n.to_str())
            .context("Нет папки копии")?
    };
    let next = if op == "previous" {
        // Even a rollback must not launch batch scripts from the saved copy.
        // They may create defaults or temporary files in their own directory.
        let saved = prior_in(&old, &vault())?;
        stage(|new| {
            setup::copy(&saved, new)?;
            ensure!(
                prior_in(&old, &vault())? == saved,
                "Файлы изменились во время проверки"
            );
            if let Some(note) = prior_note(&saved)? {
                let parent = new.parent().context("Нет папки новой копии")?;
                atomic(parent.join(PRIOR), note)?;
            }
            cancelled()
        })?
    } else {
        stage(|new| {
            setup::copy(&old, new)?;
            match op {
                "ip-update" => service_lists::install(new, digest)?,
                s if s.starts_with("ip-") => service_lists::mode(new, &s[3..])?,
                s if s.starts_with("game-") => {
                    let (_, tcp, udp) = game_settings(new)?;
                    atomic(
                        new.join(GAME),
                        format!("mode={}\r\ntcp={tcp}\r\nudp={udp}\r\n", &s[5..]),
                    )?;
                }
                s if s.starts_with("yt-") => atomic(new.join(WS), format!("mode={}\r\n", &s[3..]))?,
                _ => bail!("Неизвестный режим"),
            }
            ensure!(
                review_state(&old)?.1 == key,
                "Файлы изменились во время проверки"
            );
            atomic(
                new.parent().context("Нет папки новой копии")?.join(PRIOR),
                format!("{saved_key}\n{folder}"),
            )?;
            cancelled()
        })?
    };
    ensure!(
        validated_profiles(&next)?.contains(&p.alt),
        "В копии нет текущего профиля"
    );
    p.transaction(|p| {
        ensure!(
            running_identity(&old)? == initial && review_state(&old)?.1 == key,
            "Профиль изменился. Откройте сервис заново"
        );
        let running = initial.is_some();
        if running {
            p.stop()?;
        }
        p.root = next;
        p.owned = 0;
        if running {
            p.start(&p.alt.clone())?;
            ensure!(active(&p.root)? == Some(p.owned), "Запуск не подтверждён");
        }
        cancelled()?;
        p.save()
    })?;
    Ok(if op == "previous" {
        "Восстановлена предыдущая копия"
    } else {
        "Готово · исходные файлы сохранены, профиль прежний"
    }
    .into())
}

// A scheduled scan only reads mode.txt. It can never enter this branch.
// Bind the response to this one elevation, even if an unrelated probe finishes.
pub(super) fn execute(args: &[String]) -> Result<()> {
    let [id, op, key, digest] = args else {
        bail!("Проверьте параметры операции")
    };
    ensure!(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "Неверный номер запроса"
    );
    let result = change(op, key, digest);
    if result
        .as_ref()
        .is_ok_and(|msg| !msg.ends_with("изменений нет"))
    {
        if let Err(e) = atomic(vault().join("settings-changed"), id) {
            log(
                vault().join("service.log"),
                &format!("сброс замеров · {e:#}"),
            );
        }
        let _ = search::expire_offer();
    }
    let msg = match &result {
        Ok(s) => s.clone(),
        Err(e) => format!("{e:#}"),
    };
    atomic(vault().join(RECEIPT), format!("{id}\n{msg}"))?;
    result.map(|_| ())
}

pub(super) fn request(op: &str, state: &str, digest: Option<&str>) -> Result<String> {
    let zero = "0".repeat(64);
    let key = if matches!(op, "hosts" | "hosts-undo") {
        &zero
    } else {
        state
    };
    let digest = digest.unwrap_or(&zero);
    ensure!(
        allowed(op) && valid_key(key) && valid_key(digest),
        "Обновите данные сервиса"
    );
    let id = format!("{:032x}", stamp());
    let result = elevate(
        &exe(),
        &format!("/fixed service-ui {id} {op} {key} {digest}"),
    );
    let raw = read(vault().join(RECEIPT));
    let msg = raw.strip_prefix(&format!("{id}\n"));
    if let Err(e) = result {
        if let Some(msg) = msg {
            bail!("{msg}")
        }
        return Err(e);
    }
    Ok(msg
        .context("Нет подтверждения операции. Проверьте состояние сервиса")?
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_defaults_only_apply_to_absent_files() -> Result<()> {
        let root = env::temp_dir().join(format!("hz-settings-read-{}", stamp()));
        fs::create_dir_all(root.join("utils"))?;
        assert!(unchanged("game-disabled", &root) && unchanged("yt-ws-disorder", &root));
        fs::create_dir(root.join(WS))?;
        fs::write(root.join(GAME), [0xff, 0xff])?;
        assert!(game_settings(&root).is_err() && ws_mode(&root).is_err());
        assert!(!unchanged("game-disabled", &root) && !unchanged("yt-disabled", &root));
        fs::write(root.join(GAME), "\u{feff}mode=tcp\r\ntcp=443\r\n")?;
        assert!(unchanged("game-tcp", &root));
        assert_eq!(game_settings(&root)?.1, "443");
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn rollback_is_a_fresh_copy_and_rejects_stale_or_external_references() -> Result<()> {
        let base = env::temp_dir().join(format!("hz-settings-{}", stamp()));
        let old = base.join("zapret");
        let current = base.join(format!("build-{:032x}", stamp())).join("zapret");
        for folder in ["bin", "utils", "lists", "lua"] {
            fs::create_dir_all(old.join(folder))?;
        }
        for file in [
            "bin/winws2.exe",
            "bin/WinDivert.dll",
            "bin/WinDivert64.sys",
            "general (ALT11).bat",
            "lua/test.lua",
        ] {
            fs::write(old.join(file), "test")?;
        }
        fs::write(old.join("service.bat"), "set \"LOCAL_VERSION=2.0.0\"")?;
        fs::write(old.join("lists/ipset-all.txt"), "192.0.2.0/24\r\n")?;
        fs::write(old.join(GAME), "mode=tcp\r\ntcp=2000-4000\r\n")?;
        let key = state(&old)?;
        assert!(
            unchanged("game-tcp", &old)
                && unchanged("yt-ws-disorder", &old)
                && unchanged("ip-list", &old)
        );
        assert!(!unchanged("game-udp", &old));
        fs::create_dir_all(&current)?;
        let note = current.parent().unwrap().join(PRIOR);
        let current_key = state(&current)?;
        fs::write(&note, format!("{key}\noriginal"))?;
        let (stored, approved) = review_state(&current)?;
        assert_eq!(stored, current_key);
        fs::write(&note, format!("{key}\nbuild-{}", "a".repeat(32)))?;
        assert_ne!(review_state(&current)?.1, approved);
        fs::write(&note, format!("{key}\noriginal"))?;
        assert_eq!(review_state(&current)?.1, approved);
        let saved = prior_in(&current, &base)?;
        let dest = base.join("restore");
        setup::copy(&saved, &dest)?;
        fs::write(dest.join(GAME), "mode=udp")?;
        assert_eq!(key, state(&old)?);
        fs::write(old.join(GAME), "mode=all")?;
        assert!(prior_in(&current, &base).is_err());
        fs::write(&note, format!("{key}\nbuild-../../other"))?;
        assert!(prior_in(&current, &base).is_err());
        fs::remove_dir_all(&base)?;
        Ok(())
    }
    #[test]
    fn only_known_operations_and_strict_ranges() {
        for s in [
            "tcp",
            "game-",
            "ip-list xyz",
            "ip-none&",
            "/setup",
            "yt-../",
        ] {
            assert!(!allowed(s))
        }
        for s in ["1", "1-65535", "443,80,100-101"] {
            assert!(ports(s))
        }
        for s in [
            "01", "1-0", "0", "2-1", "1-65536", "1,", "1-2-3", "+4", "1&",
        ] {
            assert!(!ports(s))
        }
        let (m, t, u) = game_file("mode=all\r\ntcp=443, 8443\r\nudp=80-79\r\n");
        assert_eq!(
            (m.as_str(), t.as_str(), u.as_str()),
            ("all", "443,8443", DEFAULT_PORTS)
        );
        assert_eq!(game_file("tcp").0, "tcp");
    }
}
