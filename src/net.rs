use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, SocketAddr};
use windows_sys::Win32::Storage::FileSystem::*;
pub const ZAP_HASH: &str = "D684DD566FF286A4C4FC5615E06455058859F01E98142E2853468A9509AC3D70";
const TG_HASH: &str = "859575CED24C65FADFA189BEF8C75611F3F0A149633E553320434625FA84D67A";
pub const TG: &str = "TgWsProxy_windows.exe";
pub const ZAP_DECLINED: &str = "Обновление zapret отменено";
pub const RELEASES: &str = "https://github.com/tinipo/happy-zapret/releases/latest";
fn verify(bytes: &[u8], hash: &str) -> Result<()> {
    ensure!(
        format!("{:x}", Sha256::digest(bytes)).eq_ignore_ascii_case(hash.trim()),
        "Не совпала сумма SHA-256"
    );
    Ok(())
}
fn get(url: &str, timeout: u64) -> Result<reqwest::blocking::Response> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("happy-zapret/2")
        .no_proxy()
        .timeout(ms(timeout))
        .https_only(true)
        .build()?
        .get(url)
        .send()?
        .error_for_status()?)
}
const MAX_ASSET: u64 = 128 * 1024 * 1024;
const MAX_RELEASE: u64 = 4 * 1024 * 1024;
pub(super) fn read_asset(
    input: impl std::io::Read,
    size: Option<u64>,
    limit: u64,
) -> Result<Vec<u8>> {
    use std::io::Read;
    ensure!(
        size.is_none_or(|n| n <= limit),
        "Файл обновления слишком большой"
    );
    let mut b = Vec::with_capacity(usize::try_from(size.unwrap_or(0).min(8 * 1024 * 1024))?);
    input.take(limit.saturating_add(1)).read_to_end(&mut b)?;
    ensure!(b.len() as u64 <= limit, "Файл обновления слишком большой");
    ensure!(
        size.is_none_or(|n| n == b.len() as u64),
        "Неполная загрузка"
    );
    Ok(b)
}
fn fetch(url: &str, hash: &str) -> Result<Vec<u8>> {
    let response = get(url, 90000)?;
    let size = response.content_length();
    let b = read_asset(response, size, MAX_ASSET)?;
    verify(&b, hash)?;
    Ok(b)
}
#[test]
fn download_limits_also_cover_unknown_and_mismatched_sizes() {
    assert_eq!(read_asset(&b"abc"[..], None, u64::MAX).unwrap(), b"abc");
    assert_eq!(read_asset(&b"abc"[..], Some(3), 3).unwrap(), b"abc");
    assert!(read_asset(&b"abcd"[..], None, 3).is_err());
    assert!(read_asset(&b"ab"[..], Some(3), 3).is_err());
    assert!(read_asset(&b"a"[..], Some(u64::MAX), 3).is_err());
}
fn read_release(response: reqwest::blocking::Response) -> Result<Value> {
    let size = response.content_length();
    let bytes = read_asset(response, size, MAX_RELEASE)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn release(repo: &str) -> Result<Value> {
    read_release(get(
        &format!("https://api.github.com/repos/Flowseal/{repo}/releases/latest"),
        8000,
    )?)
}
pub fn version(p: &Path) -> String {
    let s = read(p.join("service.bat"));
    s.split_once("LOCAL_VERSION=")
        .map(|x| {
            x.1.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
                .collect()
        })
        .unwrap_or_default()
}
pub fn filever(p: &Path) -> String {
    // SAFETY: the UTF-16 paths are terminated, the u32 buffer covers size bytes
    // and stays alive through the checked, unaligned read of the queried field.
    unsafe {
        let p = w(p);
        let size = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
        if size == 0 || size > 16 * 1024 * 1024 {
            return "—".into();
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
        let ptr = buf.as_mut_ptr().cast();
        let mut info = null_mut();
        let mut n = 0;
        if GetFileVersionInfoW(p.as_ptr(), 0, size, ptr) == 0
            || VerQueryValueW(ptr, w("\\").as_ptr(), &mut info, &mut n) == 0
            || info.is_null()
            || (n as usize) < size_of::<VS_FIXEDFILEINFO>()
            || !version_range(ptr.addr(), size, info.addr(), size_of::<VS_FIXEDFILEINFO>())
        {
            return "—".into();
        }
        let f = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        if f.dwSignature != 0xfeef04bd {
            return "—".into();
        }
        format!(
            "{}.{}.{}",
            f.dwFileVersionMS >> 16,
            f.dwFileVersionMS & 65535,
            f.dwFileVersionLS >> 16
        )
    }
}
fn version_range(base: usize, bytes: u32, field: usize, length: usize) -> bool {
    field
        .checked_sub(base)
        .and_then(|offset| offset.checked_add(length))
        .is_some_and(|end| end <= bytes as usize)
}
#[test]
fn version_fields_stay_in_the_buffer() {
    assert!(version_range(100, 8, 102, 6));
    assert!(!version_range(100, 8, 101, 8));
    assert!(!version_range(100, 8, 99, 2));
    assert!(!version_range(100, 8, 102, usize::MAX));
}
fn ver(s: &str) -> Option<([u32; 3], &str)> {
    let digits = s.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let mut parts = digits.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    parts
        .next()
        .is_none()
        .then_some(([major, minor, patch], s.strip_prefix(digits)?))
}
pub fn latest() -> Result<(String, String)> {
    let r = release("zapret-discord-youtube")?;
    let (version, hash, _) = zap_asset(&r)?;
    Ok((version.into(), hash.into()))
}

fn published(r: &Value) -> bool {
    ["draft", "prerelease"]
        .iter()
        .all(|&key| r.get(key).and_then(Value::as_bool) == Some(false))
}
fn zap_asset(r: &Value) -> Result<(&str, &str, u64)> {
    let v = r
        .get("tag_name")
        .and_then(Value::as_str)
        .context("Нет версии")?;
    ensure!(
        valid_zap_tag(v) && published(r),
        "Нет стабильного релиза zapret"
    );
    let (_, hash, size) = release_asset(
        v,
        r,
        "Flowseal/zapret-discord-youtube",
        &format!("zapret-discord-youtube-{v}.zip"),
    )?;
    Ok((v, hash, size))
}
pub fn download_zap(root: &Path, v: &str, hash: &str) -> Result<()> {
    download_zap_checked(root, v, hash, None)
}
fn download_zap_checked(
    root: &Path,
    v: &str,
    hash: &str,
    expected_size: Option<u64>,
) -> Result<()> {
    ensure!(valid_zap_tag(v), "Неизвестная версия zapret");
    let prefix = format!("zapret-discord-youtube-{v}");
    let b = fetch(
        &format!(
            "https://github.com/Flowseal/zapret-discord-youtube/releases/download/{v}/{prefix}.zip"
        ),
        hash,
    )?;
    ensure!(
        expected_size.is_none_or(|size| size == b.len() as u64),
        "Неверный размер архива zapret"
    );
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(b))?;
    let mut remaining = 512 * 1024 * 1024u64;
    for i in 0..zip.len() {
        let f = zip.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let path = f.enclosed_name().context("Неверный путь ZIP")?;
        let rel = path.strip_prefix(&prefix)?;
        ensure!(
            !rel.as_os_str().is_empty()
                && rel
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
                && !rel.to_string_lossy().contains(':'),
            "Неверный путь ZIP"
        );
        let to = root.join(rel);
        fs::create_dir_all(to.parent().context("Нет родительской папки ZIP")?)?;
        use std::io::Read;
        let size = f.size();
        ensure!(size <= remaining, "Превышен размер распакованного архива");
        let written = std::io::copy(
            &mut f.take(size.saturating_add(1)),
            &mut fs::File::create_new(to)?,
        )?;
        ensure!(written == size, "Неверная длина файла в архиве");
        remaining = remaining
            .checked_sub(written)
            .context("Превышен размер распакованного архива")?;
    }
    ensure!(valid(root) && version(root) == v, "Неполная сборка");
    Ok(())
}
fn transfer(old: &Path, new: &Path) -> Result<()> {
    for sub in ["", "lists", "utils", "bin"] {
        let dir = old.join(sub);
        if !dir.try_exists()? {
            continue;
        }
        safe(&dir)?;
        fs::create_dir_all(new.join(sub))?;
        for e in fs::read_dir(dir)? {
            let e = e?;
            let name = e.file_name();
            let n = name.to_string_lossy().to_lowercase();
            if n.starts_with("hosts")
                || sub == "lists" && (n.ends_with("-user.txt") || n.starts_with("ipset-all.txt"))
                || sub == "utils" && n.ends_with(".enabled")
            {
                safe(&e.path())?;
                if !e.file_type()?.is_file() {
                    continue;
                }
                fs::copy(e.path(), new.join(sub).join(name))?;
            }
        }
    }
    Ok(())
}
pub fn newer(a: &str, b: &str) -> bool {
    ver(a) > ver(b)
}
fn valid_zap_tag(tag: &str) -> bool {
    tag.bytes()
        .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'.')
        && ver(tag).is_some()
}
pub fn update(p: &mut Profile, expected: Option<(&String, &String)>) -> Result<()> {
    let release = release("zapret-discord-youtube")?;
    let (v, hash, size) = zap_asset(&release)?;
    if let Some((approved_version, approved_hash)) = expected {
        ensure!(
            approved_version == v && approved_hash.eq_ignore_ascii_case(hash),
            "Релиз zapret изменился. Проверьте обновления ещё раз."
        );
    }
    if !newer(v, &version(&p.root)) {
        report(100, "Установлена актуальная версия", "");
        return Ok(());
    }
    report(20, "Скачиваю и проверяю zapret…", "");
    let mut q = p.clone();
    q.root = stage(|root| {
        download_zap_checked(root, v, hash, Some(size))?;
        report(55, "Переношу пользовательские файлы…", "");
        transfer(&p.root, root)?;
        ensure!(profiles(root).contains(&p.alt), "Нет текущего профиля");
        cancelled()
    })?;
    p.activate_staged(q).context("Обновление отменено")
}
pub fn tgpath() -> P {
    let path = home().join(TG);
    if !path.exists() {
        if let Ok(folder) = known(&FOLDERID_Downloads) {
            let old = folder.join(TG);
            if old.is_file() && checked_binary(&old, TG_HASH).is_ok() {
                return old;
            }
        }
    }
    path
}
pub fn download_tg() -> Result<()> {
    atomic(
        home().join(TG),
        fetch(
            &format!("https://github.com/Flowseal/tg-ws-proxy/releases/download/v1.12.0/{TG}"),
            TG_HASH,
        )?,
    )
}
fn connections(ids: &[u32], port: u16, ip: Ipv4Addr) -> Option<usize> {
    use windows_sys::Win32::NetworkManagement::IpHelper::GetExtendedTcpTable;
    let mut n = 0;
    // SAFETY: a null table asks for the required size in the writable DWORD.
    if unsafe { GetExtendedTcpTable(null_mut(), &mut n, 0, 2, 5, 0) } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    for _ in 0..3 {
        if !(4..=64 * 1024 * 1024).contains(&n) {
            return None;
        }
        let mut b = vec![0u32; (n as usize).div_ceil(size_of::<u32>())];
        // SAFETY: b is DWORD-aligned, writable for n bytes, and never resized
        // during the call. A growing TCP table is retried with the new size.
        match unsafe { GetExtendedTcpTable(b.as_mut_ptr().cast(), &mut n, 0, 2, 5, 0) } {
            0 => return tcp_counts(&b, ids, port, ip),
            ERROR_INSUFFICIENT_BUFFER => continue,
            _ => return None,
        }
    }
    None
}
fn tcp_counts(table: &[u32], ids: &[u32], port: u16, ip: Ipv4Addr) -> Option<usize> {
    let (&n, rows) = table.split_first()?;
    let rows = rows.as_chunks::<6>().0.get(..n as usize)?;
    let mut count = 0usize;
    let mut ok = false;
    for &[state, address, local, remote, _, pid] in rows {
        if !ids.contains(&pid) {
            continue;
        }
        let addr = Ipv4Addr::from(address.to_le_bytes());
        let [hi, lo, _, _] = local.to_le_bytes();
        let local = u16::from_be_bytes([hi, lo]);
        if state == 2 && local == port && (addr == ip || addr.is_unspecified()) {
            ok = true
        }
        if state == 5 && local != port && remote & 255 != 127 {
            count = count.checked_add(1)?;
        }
    }
    ok.then_some(count)
}
#[test]
fn tcp_rows_require_a_complete_table_and_matching_listener() {
    let ip = Ipv4Addr::LOCALHOST;
    let port = u32::from(1080u16.to_be());
    let table = [2, 2, 0, port, 0, 0, 55, 5, 0, 0, 1, 0, 55];
    assert_eq!(tcp_counts(&table, &[55], 1080, ip), Some(1));
    assert_eq!(tcp_counts(&table, &[99], 1080, ip), None);
    assert_eq!(tcp_counts(&table[..12], &[55], 1080, ip), None);
    assert_eq!(tcp_counts(&[u32::MAX], &[55], 1080, ip), None);
}
// Keep a read-only handle with Windows write/delete sharing disabled from
// verification through CreateProcess. A plain existence check is not sufficient.
fn lock_binary(path: &Path) -> Result<(fs::File, String)> {
    use std::os::windows::fs::OpenOptionsExt;
    safe(path)?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest)?;
    Ok((file, format!("{:x}", digest.finalize())))
}

fn checked_binary(path: &Path, expected: &str) -> Result<fs::File> {
    let (guard, digest) = lock_binary(path)?;
    ensure!(
        digest.eq_ignore_ascii_case(expected.trim()),
        "Не совпала сумма SHA-256"
    );
    Ok(guard)
}

fn check_proxy_digest(digest: &str, metadata: impl FnOnce() -> Result<Value>) -> Result<()> {
    if TG_HASH.eq_ignore_ascii_case(digest) {
        return Ok(());
    }
    // A manually updated official build may have a different hash.
    let r = metadata().context("Не удалось подтвердить версию TGWSProxy через GitHub")?;
    ensure!(published(&r), "Нет стабильного релиза TGWSProxy");
    let tag = r
        .get("tag_name")
        .and_then(Value::as_str)
        .context("Нет версии TGWSProxy")?;
    let (_, hash, _) = release_asset(tag, &r, "Flowseal/tg-ws-proxy", TG)?;
    ensure!(
        digest.len() == 64
            && digest.bytes().all(|c| c.is_ascii_hexdigit())
            && hash.eq_ignore_ascii_case(digest),
        "TGWSProxy не совпадает с официальной сборкой. Запуск отменён"
    );
    Ok(())
}

// A newer release on GitHub must not invalidate an installed official build.
// Check the digest for this exact version while keeping the file locked.
fn verified_proxy(path: &Path) -> Result<(fs::File, String)> {
    let (guard, digest) = lock_binary(path)?;
    check_proxy_digest(&digest, || {
        let tag = format!("v{}", filever(path));
        ensure!(stable_tag(&tag), "Неизвестная версия прокси");
        let r = read_release(get(
            &format!("https://api.github.com/repos/Flowseal/tg-ws-proxy/releases/tags/{tag}"),
            8000,
        )?)?;
        ensure!(
            r.get("tag_name").and_then(Value::as_str) == Some(tag.as_str()),
            "Изменился исходный релиз"
        );
        Ok(r)
    })?;
    Ok((guard, digest))
}

fn checked_proxy(path: &Path) -> Result<fs::File> {
    Ok(verified_proxy(path)?.0)
}

pub fn restart_proxy() -> Result<()> {
    let path = tgpath();
    let verified = checked_proxy(&path)?;
    for (pid, p) in processes(TG) {
        if same(&path, &p) && processes(TG).iter().any(|e| e.0 == pid) {
            terminate(pid, &path)?;
        }
    }
    thread::sleep(ms(250));
    let local = telegram_inner(path, Some(verified))?;
    atomic(home().join("telegram-status.txt"), &local)?;
    report(100, &local, "");
    Ok(())
}
pub fn telegram() -> Result<String> {
    telegram_inner(tgpath(), None)
}
fn telegram_inner(path: P, mut verified: Option<fs::File>) -> Result<String> {
    ensure!(path.exists(), "TGWSProxy не установлен");
    let cfg = known(&FOLDERID_RoamingAppData)?.join(r"TgWsProxy\config.json");
    let ids = || {
        processes(TG)
            .into_iter()
            .filter(|x| same(&x.1, &path))
            .map(|x| x.0)
            .collect::<Vec<_>>()
    };
    let mut start = || -> Result<()> {
        cancelled()?;
        // SAFETY: this reads the current token and takes no pointers.
        let elevated = unsafe { IsUserAnAdmin() } != 0;
        ensure!(!elevated, "Запустите без повышения прав");
        if verified.is_none() {
            verified = Some(checked_proxy(&path)?);
        }
        cancelled()?;
        Command::new(&path)
            .current_dir(path.parent().context("Нет папки TGWSProxy")?)
            .spawn()?;
        Ok(())
    };
    if !cfg.exists() && ids().is_empty() {
        start()?;
        for _ in 0..60 {
            if cfg.exists() {
                break;
            }
            cancel::USER.wait(ms(250))?
        }
    }
    let settings = read_asset(
        fs::File::open(cfg).context("Завершите настройку TGWSProxy")?,
        None,
        1024 * 1024,
    )?;
    let c: Value =
        serde_json::from_slice(settings.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&settings))
            .context("Завершите настройку TGWSProxy")?;
    let port = u16::try_from(
        c.get("port")
            .and_then(Value::as_u64)
            .context("Проверьте порт")?,
    )?;
    ensure!(port > 0, "Проверьте порт");
    let ip = match c
        .get("host")
        .and_then(Value::as_str)
        .context("Проверьте адрес TGWSProxy")?
    {
        "localhost" | "0.0.0.0" => Ipv4Addr::LOCALHOST,
        a => a.parse()?,
    };
    ensure!(ip.is_loopback(), "Нужен локальный IPv4");
    let addr = SocketAddr::from((ip, port));
    if ids().is_empty() {
        ensure!(std::net::TcpListener::bind(addr).is_ok(), "Порт занят");
        start()?
    }
    for i in 0..32 {
        cancelled()?;
        if let Some(n) = connections(&ids(), port, ip) {
            if i >= 12 || n > 0 {
                cancel::USER.run(async {
                    tokio::time::timeout(ms(2000), tokio::net::TcpStream::connect(addr)).await??;
                    Ok(())
                })?;
                return Ok(format!("Порт {port} открыт  ·  внешних TCP: {n}"));
            }
        }
        cancel::USER.wait(ms(350))?
    }
    bail!("Нет ответа на порту {port}")
}
#[cfg(any(feature = "terminal", test))]
fn tg_api() -> Result<String> {
    let r: Value = cancel::USER.run(async {
        let mut response = reqwest::Client::builder()
            .user_agent("happy-zapret/2")
            .no_proxy()
            .timeout(ms(8000))
            .https_only(true)
            .build()?
            .get("https://api.github.com/repos/Flowseal/tg-ws-proxy/releases/latest")
            .send()
            .await?
            .error_for_status()?;
        let expected = response.content_length();
        ensure!(
            expected.is_none_or(|size| size <= MAX_RELEASE),
            "Слишком большой ответ GitHub"
        );
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                body.len().saturating_add(chunk.len()) as u64 <= MAX_RELEASE,
                "Слишком большой ответ GitHub"
            );
            body.extend_from_slice(&chunk);
        }
        ensure!(
            expected.is_none_or(|size| size == body.len() as u64),
            "Неполный ответ GitHub"
        );
        Ok(serde_json::from_slice::<Value>(&body)?)
    })?;
    let tag = r
        .get("tag_name")
        .and_then(Value::as_str)
        .context("Нет версии")?;
    ensure!(
        stable_tag(tag) && published(&r),
        "Нет стабильного релиза TGWSProxy"
    );
    let v = tag.strip_prefix('v').context("Нет версии TGWSProxy")?;
    release_asset(tag, &r, "Flowseal/tg-ws-proxy", TG)?;
    Ok(if newer(v, &filever(&tgpath())) {
        v.to_string()
    } else {
        String::new()
    })
}
pub fn launch_update(p: &Path, hash: &str) -> Result<()> {
    let _verified = checked_binary(p, hash)?;
    let v = filever(p);
    ensure!(
        happy_file(p) && newer(&v, VERSION),
        "Нужна более новая версия happy zapret"
    );
    if ask(&format!("SHA-256 совпадает. Открыть установщик {v}?")) {
        Command::new(p).current_dir(vault()).spawn()?;
    }
    Ok(())
}
fn stable_tag(tag: &str) -> bool {
    tag.strip_prefix('v')
        .is_some_and(|v| v.bytes().all(|c| c.is_ascii_digit() || c == b'.') && ver(v).is_some())
}
pub fn available(tag: &str) -> Option<String> {
    (stable_tag(tag) && newer(tag.strip_prefix('v')?, VERSION)).then(|| tag.to_string())
}
const APP_API: &str = "https://api.github.com/repos/tinipo/happy-zapret/releases";
const SETUP: &str = "happy-zapret-setup.exe";

// Releases are public. A failed anonymous request must never lead to local credential access.
fn app_release() -> Result<(String, Value)> {
    let r = read_release(
        get(&format!("{APP_API}/latest"), 4500)
            .context("Не удалось получить публичный релиз happy zapret")?,
    )
    .context("Некорректный ответ GitHub")?;
    let tag = r
        .get("tag_name")
        .and_then(Value::as_str)
        .context("Нет версии")?;
    ensure!(stable_tag(tag) && published(&r), "Нет стабильной версии");
    Ok((tag.into(), r))
}
pub fn latest_app_tag() -> Result<String> {
    let (tag, release) = app_release()?;
    if available(&tag).is_some() {
        setup_asset(&tag, &release)?;
    }
    Ok(tag)
}

fn setup_asset<'a>(tag: &str, r: &'a Value) -> Result<(String, &'a str, u64)> {
    release_asset(tag, r, "tinipo/happy-zapret", SETUP)
}

fn release_asset<'a>(
    tag: &str,
    r: &'a Value,
    repo: &str,
    name: &str,
) -> Result<(String, &'a str, u64)> {
    let valid_tag = if repo == "Flowseal/zapret-discord-youtube" {
        valid_zap_tag(tag)
    } else {
        stable_tag(tag)
    };
    ensure!(valid_tag && r["tag_name"] == tag, "Релиз изменился");
    let mut assets = r["assets"]
        .as_array()
        .context("Нет списка файлов")?
        .iter()
        .filter(|x| x["name"] == name);
    let asset = assets.next().context("Нет файла для Windows")?;
    ensure!(
        assets.next().is_none() && asset["state"] == "uploaded",
        "Неоднозначный или неполный релиз"
    );
    let url = format!("https://github.com/{repo}/releases/download/{tag}/{name}");
    ensure!(
        asset["browser_download_url"].as_str() == Some(url.as_str()),
        "Неожиданный адрес файла"
    );
    let size = asset["size"]
        .as_u64()
        .filter(|n| (1..=MAX_ASSET).contains(n))
        .context("Некорректный размер файла")?;
    let hash = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .context("Нет корректной суммы SHA-256")?;
    Ok((url, hash, size))
}

#[cfg(feature = "terminal")]
include!("proxy_update.rs");

fn download_app(tag: &str, r: &Value, d: &Path) -> Result<String> {
    let (url, hash, size) = setup_asset(tag, r)?;
    let bytes = fetch(&url, hash)?;
    ensure!(
        bytes.len() as u64 == size,
        "Размер установщика не совпадает с релизом"
    );
    let p = d.join(SETUP);
    atomic(p.clone(), bytes)?;
    report(70, "Проверяю SHA-256 и версию…", "");
    let _verified = checked_binary(&p, hash)?;
    ensure!(
        happy_file(&p) && ver(&filever(&p)) == tag.strip_prefix('v').and_then(ver),
        "Версия файла не соответствует релизу"
    );
    Ok(hash.into())
}
pub fn update_app(expected: &str) -> Result<()> {
    report(10, "Проверяю релиз…", "");
    let (tag, r) = app_release()?;
    ensure!(
        tag == expected && available(&tag).is_some(),
        "Релиз изменился. Проверьте версию снова."
    );
    report(30, &format!("Скачиваю happy zapret {tag}…"), "");
    let d = env::temp_dir().join(format!("happy-{}", stamp()));
    fs::create_dir(&d)?;
    let result = (|| -> Result<()> {
        let hash = download_app(&tag, &r, &d)?;
        report(
            85,
            "Установка и перезапуск · подтвердите запрос Windows",
            "",
        );
        let installer = d.join(SETUP);
        let verified = checked_binary(&installer, &hash)?;
        let mut child = hidden(installer)
            .current_dir(vault())
            .args(["/apply-update", &hash])
            .spawn()?;
        drop(verified);
        let status = child.wait()?;
        ensure!(status.success(), "Обновление отменено или не завершено");
        let _installed = checked_binary(&exe(), &hash)?;
        report(100, "happy zapret обновлён", "");
        Ok(())
    })();
    let _ = fs::remove_file(d.join(SETUP));
    let _ = fs::remove_dir(d);
    result
}

// The installed UI is closed by setup. This unelevated process survives to restart it.
pub fn apply_update(hash: &str) -> Result<()> {
    let file = env::current_exe()?;
    let _verified = checked_binary(&file, hash)?;
    ensure!(
        read(vault().join("ready")).trim() == sid()? && newer(VERSION, &filever(&exe())),
        "Нет подходящей установки для обновления"
    );
    elevate(&file, "/setup /keep")?;
    let _installed = checked_binary(&exe(), hash)?;
    let stage = file
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .and_then(|s| s.strip_prefix("happy-"))
        .and_then(|s| s.parse::<u128>().ok())
        .unwrap_or_default();
    Command::new(exe())
        .arg("/updated")
        .arg(stage.to_string())
        .current_dir(vault())
        .spawn()?;
    Ok(())
}
// Only remove our own verified installer from the matching staging directory.
pub fn clear_stage(arg: &str) {
    let Some(id) = arg.parse::<u128>().ok().filter(|n| *n > 0) else {
        return;
    };
    let d = env::temp_dir().join(format!("happy-{id}"));
    let p = d.join(SETUP);
    if safe(&p).is_err() || !same(&env::current_exe().unwrap_or_default(), &exe()) {
        return;
    }
    let (Ok((_, a)), Ok((_, b))) = (lock_binary(&p), lock_binary(&exe())) else {
        return;
    };
    if a != b {
        return;
    }
    for _ in 0..10 {
        if fs::remove_file(&p).is_ok() {
            let _ = fs::remove_dir(&d);
            break;
        }
        thread::sleep(ms(100));
    }
}
#[test]
fn checked_proxy_never_trusts_a_filename_or_missing_metadata() -> Result<()> {
    use serde_json::json;
    check_proxy_digest(TG_HASH, || panic!("pinned release must work offline"))?;
    let digest = "b".repeat(64);
    let valid = json!({"tag_name":"v1.13.0","draft":false,"prerelease":false,"assets":[
        {"name":TG,"state":"uploaded","size":1340,
         "browser_download_url":format!("https://github.com/Flowseal/tg-ws-proxy/releases/download/v1.13.0/{TG}"),
         "digest":format!("sha256:{digest}")}
    ]});
    check_proxy_digest(&digest, || Ok(valid.clone()))?;
    assert!(check_proxy_digest(&"a".repeat(64), || Ok(valid.clone())).is_err());
    assert!(check_proxy_digest(&digest, || bail!("offline")).is_err());
    for key in ["name", "state", "digest", "size", "browser_download_url"] {
        let mut invalid = valid.clone();
        invalid["assets"][0][key] = Value::Null;
        assert!(check_proxy_digest(&digest, || Ok(invalid)).is_err());
    }
    Ok(())
}

#[test]
fn zap_update_requires_one_complete_archive_for_the_approved_release() {
    use serde_json::json;
    let digest = "f".repeat(64);
    let good = json!({
        "tag_name":"2.0.1a", "draft":false, "prerelease":false, "assets":[{
            "name":"zapret-discord-youtube-2.0.1a.zip", "state":"uploaded", "size":16384,
            "browser_download_url":"https://github.com/Flowseal/zapret-discord-youtube/releases/download/2.0.1a/zapret-discord-youtube-2.0.1a.zip",
            "digest":format!("sha256:{digest}")
        }]
    });
    assert_eq!(
        zap_asset(&good).unwrap(),
        ("2.0.1a", digest.as_str(), 16384)
    );
    for field in ["draft", "prerelease", "tag_name"] {
        let mut bad = good.clone();
        bad[field] = Value::Null;
        assert!(zap_asset(&bad).is_err());
    }
    for (field, value) in [
        ("state", json!("pending")),
        ("digest", json!("sha256:bad")),
        ("size", json!(0)),
        ("size", json!(MAX_ASSET + 1)),
        (
            "browser_download_url",
            json!("https://example.invalid/other"),
        ),
    ] {
        let mut bad = good.clone();
        bad["assets"][0][field] = value;
        assert!(zap_asset(&bad).is_err(), "{field}");
    }
    let mut duplicates = good.clone();
    duplicates["assets"]
        .as_array_mut()
        .unwrap()
        .push(good["assets"][0].clone());
    assert!(zap_asset(&duplicates).is_err());
}

#[test]
fn checked_file_is_read_locked_through_launch() -> Result<()> {
    let p = env::temp_dir().join(format!("hz-read-lock-{}.tmp", stamp()));
    fs::write(&p, b"abc")?;
    assert!(checked_binary(&p, TG_HASH).is_err());
    let file = checked_binary(&p, &format!("{:x}", Sha256::digest(b"abc")))?;
    assert!(fs::OpenOptions::new().write(true).open(&p).is_err());
    assert_eq!(fs::read(&p)?, b"abc");
    drop(file);
    fs::remove_file(p)?;
    Ok(())
}

#[test]
fn public_installer_metadata_is_bound_to_the_tag_and_asset() {
    use serde_json::json;
    let valid = json!({
        "tag_name":"v2.5.2", "assets":[{
            "name":SETUP, "state":"uploaded", "size":3448832,
            "browser_download_url":"https://github.com/tinipo/happy-zapret/releases/download/v2.5.2/happy-zapret-setup.exe",
            "digest":format!("sha256:{}", "a".repeat(64))
        }]
    });
    let (_, hash, size) = setup_asset("v2.5.2", &valid).unwrap();
    assert_eq!((hash.len(), size), (64, 3448832));
    assert!(setup_asset("v2.5.3", &valid).is_err());
    for (field, value) in [
        ("digest", json!("sha256:bad")),
        ("digest", json!(format!("sha256:{}", "x".repeat(64)))),
        ("name", json!("other.exe")),
        ("size", json!(0)),
        ("state", json!("starter")),
        (
            "browser_download_url",
            json!("https://example.invalid/installer.exe"),
        ),
    ] {
        let mut r = valid.clone();
        r["assets"][0][field] = value;
        assert!(setup_asset("v2.5.2", &r).is_err(), "{field}");
    }
    let mut dup = valid.clone();
    dup["assets"]
        .as_array_mut()
        .unwrap()
        .push(valid["assets"][0].clone());
    assert!(setup_asset("v2.5.2", &dup).is_err());
}
#[test]
fn update_guards() {
    assert!(available("v2.2").is_none());
    assert!(available(&format!("v{VERSION}")).is_none());
    assert!(available("v2.3/../setup").is_none());
    assert!(apply_update("bad digest").is_err());
    let r = serde_json::json!({"assets":[{"name":SETUP}]});
    assert!(download_app("v2.3", &r, Path::new(".")).is_err());
}
#[test]
#[ignore]
fn app_asset_live() -> Result<()> {
    let (tag, r) = app_release()?;
    let d = env::temp_dir().join(format!("happy-test-{}", stamp()));
    fs::create_dir(&d)?;
    let result = download_app(&tag, &r, &d);
    let _ = fs::remove_file(d.join(SETUP));
    let _ = fs::remove_dir(d);
    println!("Verified {tag} {}", result?);
    Ok(())
}
#[test]
fn stable_versions() {
    assert!(available("v2.1").is_none());
    assert!(available("v2.1.0").is_none());
    assert!(available("v2.2-beta").is_none());
    assert_eq!(available("v2.10").as_deref(), Some("v2.10"));
}
#[test]
fn versions() {
    assert_eq!(
        happy_file(&env::current_exe().unwrap()),
        !cfg!(feature = "motion-preview")
    );
    assert!(newer("1.10", "1.9.9"));
    assert!(!newer("1.3", "1.3.0"));
    assert!(verify(b"bad", ZAP_HASH).is_err());
}

#[test]
fn transfer_user_files() -> Result<()> {
    let temp = env::temp_dir().join(format!("happy-test-{}", stamp()));
    let src = temp.join("old");
    let dst = temp.join("new");
    for p in [&src, &dst] {
        fs::create_dir_all(p.join("lists"))?
    }
    fs::write(src.join("hosts"), "hosts")?;
    fs::create_dir(src.join("hosts-old"))?;
    fs::write(src.join("lists/ipset-all.txt"), "custom")?;
    let a = "general (ALT11).bat";
    fs::write(src.join(a), "Minecraft Hypixel")?;
    let official = b"8443,%GameFilterTCP% \r\n%YoutubeWSProfile% ^\r\n";
    fs::write(dst.join(a), official)?;
    transfer(&src, &dst)?;
    assert_eq!(read(dst.join("hosts")), "hosts");
    assert!(!dst.join("hosts-old").try_exists()?);
    assert_eq!(read(dst.join("lists/ipset-all.txt")), "custom");
    assert_eq!(fs::read(src.join(a))?, b"Minecraft Hypixel");
    assert_eq!(fs::read(dst.join(a))?, official);
    fs::remove_dir_all(temp)?;
    Ok(())
}
#[test]
#[ignore]
fn archive() -> Result<()> {
    let d = env::temp_dir().join(format!("happy-test-{}", stamp()));
    download_zap(&d, "2.0.0", ZAP_HASH)?;
    assert!(valid(&d));
    let list = profiles(&d);
    assert_eq!(list.len(), 24);
    assert!(list.iter().any(|a| !short(a).starts_with("ALT")));
    fs::remove_dir_all(d)?;
    Ok(())
}

fn happy_file(p: &Path) -> bool {
    // SAFETY: the paths are terminated. The result is checked against the
    // still-live version buffer for both its UTF-16 alignment and byte range.
    unsafe {
        let p = w(p);
        let size = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
        if size == 0 || size > 16 * 1024 * 1024 {
            return false;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
        let ptr = buf.as_mut_ptr().cast();
        let mut info = null_mut();
        let mut n = 0;
        if GetFileVersionInfoW(p.as_ptr(), 0, size, ptr) == 0
            || VerQueryValueW(
                ptr,
                w(r"\StringFileInfo\040904b0\ProductName").as_ptr(),
                &mut info,
                &mut n,
            ) == 0
            || n == 0
            || info.is_null()
            || !info.cast::<u16>().is_aligned()
            || !(n as usize)
                .checked_mul(size_of::<u16>())
                .is_some_and(|len| version_range(ptr.addr(), size, info.addr(), len))
        {
            return false;
        }
        string(std::slice::from_raw_parts(info.cast(), n as usize)) == NAME
    }
}
#[cfg(any(feature = "terminal", test))]
pub fn tg_release() -> Result<String> {
    cancelled()?;
    fn tg_redirect() -> Result<String> {
        cancelled()?;
        let cl = reqwest::Client::builder()
            .user_agent("happy-zapret/2")
            .no_proxy()
            .https_only(true)
            .timeout(ms(7000))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let r = cancel::USER.run(async {
            Ok(cl
                .head("https://github.com/Flowseal/tg-ws-proxy/releases/latest")
                .send()
                .await?)
        })?;
        let r = r.error_for_status()?;
        ensure!(r.status().is_redirection(), "Нет ссылки на релиз TGWSProxy");
        let tag = r
            .headers()
            .get("location")
            .context("Нет релиза")?
            .to_str()?
            .strip_prefix("https://github.com/Flowseal/tg-ws-proxy/releases/tag/v")
            .context("Неизвестный адрес")?;
        ensure!(stable_tag(&format!("v{tag}")));
        Ok(if newer(tag, &filever(&tgpath())) {
            tag.to_string()
        } else {
            String::new()
        })
    }
    let result = tg_api().or_else(|primary| {
        // A network/API outage may use the alternate tag lookup. Missing
        // or conflicting release metadata must never advertise an update.
        if primary.is::<cancel::Cancelled>() || !primary.is::<reqwest::Error>() {
            return Err(primary);
        }
        tg_redirect().with_context(|| {
            format!("запасная проверка не удалась · основной запрос — {primary:#}")
        })
    });
    cancelled()?;
    result
}
