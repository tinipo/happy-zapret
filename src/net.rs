use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, SocketAddr};
use windows_sys::Win32::Storage::FileSystem::*;
pub const ZAP_HASH: &str = "D684DD566FF286A4C4FC5615E06455058859F01E98142E2853468A9509AC3D70";
const TG_HASH: &str = "859575CED24C65FADFA189BEF8C75611F3F0A149633E553320434625FA84D67A";
pub const TG: &str = "TgWsProxy_windows.exe";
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
fn fetch(url: &str, hash: &str) -> Result<Vec<u8>> {
    let b = get(url, 90000)?.bytes()?;
    verify(&b, hash)?;
    Ok(b.to_vec())
}
fn release(repo: &str) -> Result<Value> {
    Ok(get(
        &format!("https://api.github.com/repos/Flowseal/{repo}/releases/latest"),
        8000,
    )?
    .json()?)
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
    unsafe {
        let p = w(p);
        let size = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
        if size == 0 {
            return "—".into();
        }
        let mut buf = vec![0u32; size as usize];
        let ptr = buf.as_mut_ptr().cast();
        let mut info = null_mut();
        let mut n = 0;
        if GetFileVersionInfoW(p.as_ptr(), 0, size, ptr) == 0
            || VerQueryValueW(ptr, w("\\").as_ptr(), &mut info, &mut n) == 0
            || n < size_of::<VS_FIXEDFILEINFO>() as u32
        {
            return "—".into();
        }
        let f = &*info.cast::<VS_FIXEDFILEINFO>();
        format!(
            "{}.{}.{}",
            f.dwFileVersionMS >> 16,
            f.dwFileVersionMS & 65535,
            f.dwFileVersionLS >> 16
        )
    }
}
fn ver(s: &str) -> Option<([u32; 3], &str)> {
    let digits = s.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let a = digits
        .split('.')
        .map(|x| x.parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    if !(2..=3).contains(&a.len()) {
        return None;
    }
    Some(([a[0], a[1], *a.get(2).unwrap_or(&0)], &s[digits.len()..]))
}
pub fn latest() -> Result<(String, String)> {
    let r = release("zapret-discord-youtube")?;
    let v = r["tag_name"].as_str().context("Нет версии")?;
    ensure!(ver(v).is_some(), "Некорректная версия");
    let a = r["assets"]
        .as_array()
        .context("Нет файлов")?
        .iter()
        .find(|x| x["name"] == format!("zapret-discord-youtube-{v}.zip"))
        .context("Нет архива")?;
    Ok((
        v.into(),
        a["digest"]
            .as_str()
            .and_then(|x| x.strip_prefix("sha256:"))
            .context("Нет SHA-256")?
            .into(),
    ))
}
// Older folder imports retained just the numbered ALT family.
pub fn legacy_profiles(root: &Path) -> bool {
    let list = profiles(root);
    version(root) == "2.0.0" && list.len() == 14 && list.iter().all(|a| short(a).starts_with("ALT"))
}
pub fn restore_profiles(root: &Path) -> Result<()> {
    let bytes=fetch("https://github.com/Flowseal/zapret-discord-youtube/releases/download/2.0.0/zapret-discord-youtube-2.0.0.zip",ZAP_HASH)?;
    add_missing(root, &bytes)
}
fn add_missing(root: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Read;
    safe(root)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let prefix = "zapret-discord-youtube-2.0.0/";
    for file in ["service.bat", "bin/winws2.exe"] {
        let mut expected = Vec::new();
        zip.by_name(&format!("{prefix}{file}"))?
            .read_to_end(&mut expected)?;
        ensure!(
            fs::read(root.join(file))? == expected,
            "Сборка отличается от официальной"
        );
    }
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let filename = entry.name()?;
        let Some(name) = filename.strip_prefix(prefix) else {
            continue;
        };
        if name != "general.bat"
            && !name
                .strip_prefix("general (")
                .and_then(|n| n.strip_suffix(").bat"))
                .is_some_and(|id| profile_id(id) && !id.starts_with("ALT"))
        {
            continue;
        }
        let path = root.join(name);
        if path.try_exists()? {
            continue;
        }
        let tmp = root.join(format!("{}.tmp", stamp()));
        let mut out = fs::File::create_new(&tmp)?;
        let result = std::io::copy(&mut entry, &mut out);
        drop(out);
        let commit = result.and_then(|_| fs::hard_link(&tmp, &path));
        let _ = fs::remove_file(tmp);
        commit?;
    }
    Ok(())
}

pub fn download_zap(root: &Path, v: &str, hash: &str) -> Result<()> {
    let prefix = format!("zapret-discord-youtube-{v}");
    let b = fetch(
        &format!(
            "https://github.com/Flowseal/zapret-discord-youtube/releases/download/{v}/{prefix}.zip"
        ),
        hash,
    )?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(b))?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let path = f.enclosed_name().context("Неверный путь ZIP")?;
        let rel = path.strip_prefix(&prefix)?;
        ensure!(
            rel.components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
                && !rel.to_string_lossy().contains(':'),
            "Неверный путь ZIP"
        );
        let to = root.join(rel);
        fs::create_dir_all(to.parent().unwrap())?;
        std::io::copy(&mut f, &mut fs::File::create_new(to)?)?;
    }
    ensure!(valid(root) && version(root) == v, "Неполная сборка");
    Ok(())
}
fn transfer(old: &Path, new: &Path) -> Result<()> {
    for sub in ["", "lists", "utils", "bin"] {
        let dir = old.join(sub);
        if !dir.exists() {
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
                fs::copy(e.path(), new.join(sub).join(name))?;
            }
        }
    }
    let a = "general (ALT11).bat";
    let path = new.join(a);
    let s = read(&path);
    let mark = "%YoutubeWSProfile% ^";
    if read(old.join(a)).contains("Minecraft Hypixel") && !s.contains("Minecraft Hypixel") {
        ensure!(
            s.contains(mark) && s.contains("8443,%GameFilterTCP%"),
            "Не удалось перенести Hypixel"
        );
        let block="--name=\"Minecraft Hypixel\" ^\r\n--filter-tcp=25565 ^\r\n--import=i ^\r\n--out-range=-n3 ^\r\n--payload=all ^\r\n--lua-desync=multisplit:pos=1:seqovl=568:seqovl_pattern=tls_4pda:payload=all ^\r\n--new ^\r\n\r\n";
        fs::write(
            path,
            s.replace("8443,%GameFilterTCP%", "8443,25565,%GameFilterTCP%")
                .replace(mark, &format!("{block}{mark}")),
        )?;
    }
    Ok(())
}
pub fn newer(a: &str, b: &str) -> bool {
    ver(a) > ver(b)
}
pub fn update(p: &mut Profile) -> Result<()> {
    let (v, hash) = latest()?;
    if !newer(&v, &version(&p.root)) {
        report(100, "Установлена актуальная версия", "");
        return Ok(());
    }
    report(20, "Скачиваю и проверяю zapret…", "");
    let mut q = p.clone();
    q.root = stage()?;
    download_zap(&q.root, &v, &hash)?;
    report(55, "Переношу пользовательские файлы…", "");
    transfer(&p.root, &q.root)?;
    ensure!(profiles(&q.root).contains(&p.alt), "Нет текущего профиля");
    cancelled()?;
    p.activate_staged(q).context("Обновление отменено")
}
pub fn tgpath() -> P {
    let path = home().join(TG);
    let old = known(&FOLDERID_Downloads).join(TG);
    if !path.exists()
        && old.is_file()
        && verify(&fs::read(&old).unwrap_or_default(), TG_HASH).is_ok()
    {
        return old;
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
    unsafe {
        use windows_sys::Win32::NetworkManagement::IpHelper::GetExtendedTcpTable;
        let mut n = 0;
        GetExtendedTcpTable(null_mut(), &mut n, 0, 2, 5, 0);
        let mut b = vec![0u32; n as usize / 4 + 64];
        n = b.len() as u32 * 4;
        if GetExtendedTcpTable(b.as_mut_ptr().cast(), &mut n, 0, 2, 5, 0) != 0 {
            return None;
        }
        let mut count = 0;
        let mut ok = false;
        for r in b[1..].chunks_exact(6).take(b[0] as usize) {
            if !ids.contains(&r[5]) {
                continue;
            }
            let addr = Ipv4Addr::from(r[1].to_le_bytes());
            let local = u16::from_be(r[2] as u16);
            if r[0] == 2 && local == port && (addr == ip || addr.is_unspecified()) {
                ok = true
            }
            if r[0] == 5 && local != port && r[3] & 255 != 127 {
                count += 1
            }
        }
        ok.then_some(count)
    }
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
    ensure!(
        r["draft"] == false && r["prerelease"] == false,
        "Нет стабильного релиза TGWSProxy"
    );
    let asset = r["assets"]
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|x| x["name"] == TG && x["state"] == "uploaded")
        })
        .context("Нет TGWSProxy для Windows в релизе")?;
    let hash = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .context("В релизе TGWSProxy отсутствует SHA-256")?;
    ensure!(
        digest.len() == 64
            && digest.bytes().all(|c| c.is_ascii_hexdigit())
            && hash.eq_ignore_ascii_case(digest),
        "TGWSProxy не совпадает с проверенной или последней официальной сборкой. Запуск отменён"
    );
    Ok(())
}

fn checked_proxy(path: &Path) -> Result<fs::File> {
    let (guard, digest) = lock_binary(path)?;
    check_proxy_digest(&digest, || release("tg-ws-proxy"))?;
    Ok(guard)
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
    let cfg = known(&FOLDERID_RoamingAppData).join(r"TgWsProxy\config.json");
    let ids = || {
        processes(TG)
            .into_iter()
            .filter(|x| same(&x.1, &path))
            .map(|x| x.0)
            .collect::<Vec<_>>()
    };
    let mut start = || -> Result<()> {
        cancelled()?;
        ensure!(
            unsafe { IsUserAnAdmin() } == 0,
            "Запустите без повышения прав"
        );
        if verified.is_none() {
            verified = Some(checked_proxy(&path)?);
        }
        cancelled()?;
        Command::new(&path)
            .current_dir(path.parent().unwrap())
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
    let c: Value = serde_json::from_str(&read(cfg)).context("Завершите настройку TGWSProxy")?;
    let port = u16::try_from(c["port"].as_u64().unwrap_or_default())?;
    ensure!(port > 0, "Проверьте порт");
    let ip = match c["host"].as_str().unwrap_or("") {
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
fn tg_api() -> Result<String> {
    let r: Value = cancel::USER.run(async {
        Ok(reqwest::Client::builder()
            .user_agent("happy-zapret/2")
            .no_proxy()
            .timeout(ms(8000))
            .https_only(true)
            .build()?
            .get("https://api.github.com/repos/Flowseal/tg-ws-proxy/releases/latest")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    })?;
    let v = r["tag_name"]
        .as_str()
        .context("Нет версии")?
        .trim_start_matches('v');
    ensure!(
        r["assets"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["name"] == TG)),
        "Нет EXE"
    );
    Ok(if newer(v, &filever(&tgpath())) {
        format!("доступна {v}")
    } else {
        "актуально".into()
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
    (stable_tag(tag) && newer(&tag[1..], VERSION)).then(|| tag.to_string())
}
const APP_API: &str = "https://api.github.com/repos/tinipo/happy-zapret/releases";
const SETUP: &str = "happy-zapret-setup.exe";

// Releases are public. A failed anonymous request must never lead to local credential access.
fn app_release() -> Result<(String, Value)> {
    let r: Value = get(&format!("{APP_API}/latest"), 4500)
        .context("Не удалось получить публичный релиз happy zapret")?
        .json()
        .context("Некорректный ответ GitHub")?;
    let tag = r["tag_name"].as_str().context("Нет версии")?;
    ensure!(
        stable_tag(tag) && r["draft"] == false && r["prerelease"] == false,
        "Нет стабильной версии"
    );
    Ok((tag.into(), r))
}
pub fn latest_app_tag() -> Result<String> {
    Ok(app_release()?.0)
}

fn setup_asset<'a>(tag: &str, r: &'a Value) -> Result<(String, &'a str, u64)> {
    ensure!(stable_tag(tag) && r["tag_name"] == tag, "Релиз изменился");
    let mut assets = r["assets"]
        .as_array()
        .context("Нет списка файлов")?
        .iter()
        .filter(|x| x["name"] == SETUP);
    let asset = assets.next().context("Нет установщика")?;
    ensure!(
        assets.next().is_none() && asset["state"] == "uploaded",
        "Неоднозначный или неполный релиз"
    );
    let url = format!("https://github.com/tinipo/happy-zapret/releases/download/{tag}/{SETUP}");
    ensure!(
        asset["browser_download_url"].as_str() == Some(url.as_str()),
        "Неожиданный адрес установщика"
    );
    let size = asset["size"]
        .as_u64()
        .filter(|n| *n > 0)
        .context("Не указан размер установщика")?;
    let hash = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .context("Нет корректной суммы SHA-256")?;
    Ok((url, hash, size))
}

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
    verify(&fs::read(&p)?, hash)?;
    ensure!(
        happy_file(&p) && ver(&filever(&p)) == ver(&tag[1..]),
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
        Ok(())
    })();
    let _ = fs::remove_file(d.join(SETUP));
    let _ = fs::remove_dir(d);
    result
}

// The installed UI is closed by setup. This unelevated process survives to restart it.
pub fn apply_update(hash: &str) -> Result<()> {
    let file = env::current_exe()?;
    verify(&fs::read(&file)?, hash)?;
    ensure!(
        read(vault().join("ready")).trim() == sid()? && newer(VERSION, &filever(&exe())),
        "Нет подходящей установки для обновления"
    );
    elevate(&file, "/setup /keep")?;
    verify(&fs::read(exe())?, hash)?;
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
    let (Ok(a), Ok(b)) = (fs::read(&p), fs::read(exe())) else {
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
    let valid = json!({"draft":false,"prerelease":false,"assets":[
        {"name":TG,"state":"uploaded","digest":format!("sha256:{digest}")}
    ]});
    check_proxy_digest(&digest, || Ok(valid.clone()))?;
    assert!(check_proxy_digest(&"a".repeat(64), || Ok(valid.clone())).is_err());
    assert!(check_proxy_digest(&digest, || bail!("offline")).is_err());
    for key in ["name", "state", "digest"] {
        let mut invalid = valid.clone();
        invalid["assets"][0][key] = Value::Null;
        assert!(check_proxy_digest(&digest, || Ok(invalid)).is_err());
    }
    Ok(())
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
    assert!(happy_file(&env::current_exe().unwrap()));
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
    fs::write(src.join("lists/ipset-all.txt"), "custom")?;
    let a = "general (ALT11).bat";
    fs::write(src.join(a), "Minecraft Hypixel")?;
    fs::write(dst.join(a), "8443,%GameFilterTCP% \r\n%YoutubeWSProfile% ^")?;
    transfer(&src, &dst)?;
    assert_eq!(read(dst.join("hosts")), "hosts");
    assert_eq!(read(dst.join("lists/ipset-all.txt")), "custom");
    assert!(read(dst.join(a)).contains("Minecraft Hypixel"));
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
    for a in &list {
        if !short(a).starts_with("ALT") {
            fs::remove_file(d.join(format!("{a}.bat")))?;
        }
    }
    assert!(legacy_profiles(&d));
    fs::write(d.join("general (ALT11).bat"), "custom")?;
    restore_profiles(&d)?;
    assert_eq!(profiles(&d), list);
    assert_eq!(read(d.join("general (ALT11).bat")), "custom");
    fs::remove_dir_all(d)?;
    Ok(())
}

fn happy_file(p: &Path) -> bool {
    unsafe {
        let p = w(p);
        let size = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
        if size == 0 {
            return false;
        }
        let mut buf = vec![0u32; size as usize];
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
        {
            return false;
        }
        string(std::slice::from_raw_parts(info.cast(), n as usize)) == NAME
    }
}
pub fn tg_release() -> Result<String> {
    tg_release_cached(true)
}
pub fn tg_release_cached(allow_cache: bool) -> Result<String> {
    let path = home().join("tg-latest.txt");
    let cached = read(&path);
    if allow_cache
        && !cached.is_empty()
        && fs::metadata(&path)?
            .modified()?
            .elapsed()
            .is_ok_and(|t| t < ms(3600000))
    {
        return Ok(cached);
    }
    fn tg_redirect() -> Result<String> {
        cancelled()?;
        let cl = reqwest::Client::builder()
            .user_agent("happy-zapret/2")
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
        let tag = r
            .headers()
            .get("location")
            .context("Нет релиза")?
            .to_str()?
            .strip_prefix("https://github.com/Flowseal/tg-ws-proxy/releases/tag/v")
            .context("Неизвестный адрес")?;
        ensure!(ver(tag).is_some());
        Ok(if newer(tag, &filever(&tgpath())) {
            format!("доступна {tag}")
        } else {
            "актуально".into()
        })
    }
    let result = tg_api().or_else(|primary| {
        tg_redirect().with_context(|| {
            format!("запасная проверка не удалась · основной запрос — {primary:#}")
        })
    });
    match result {
        Ok(s) => {
            let _ = atomic(path, &s);
            Ok(s)
        }
        Err(_) if allow_cache && !cached.is_empty() => Ok(format!("{cached} (кэш)")),
        e => e,
    }
}
