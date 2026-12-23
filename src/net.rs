use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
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
    ensure!(profiles(&q.root).contains(&p.alt), "Нет текущего ALT");
    cancelled()?;
    let running = active(&p.root)?.is_some();
    p.stop()?;
    if let Err(e) = q.start(&p.alt).and_then(|_| q.check()) {
        q.stop()?;
        p.save()?;
        if running {
            p.start(&p.alt.clone())?
        }
        bail!("Обновление отменено · {e}")
    }
    Ok(())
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
pub fn telegram() -> Result<String> {
    let path = tgpath();
    ensure!(path.exists(), "TGWSProxy не установлен");
    let cfg = known(&FOLDERID_RoamingAppData).join(r"TgWsProxy\config.json");
    let ids = || {
        processes(TG)
            .into_iter()
            .filter(|x| same(&x.1, &path))
            .map(|x| x.0)
            .collect::<Vec<_>>()
    };
    let start = || -> Result<()> {
        ensure!(
            unsafe { IsUserAnAdmin() } == 0,
            "Запустите без повышения прав"
        );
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
            thread::sleep(ms(250))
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
        if let Some(n) = connections(&ids(), port, ip) {
            if i >= 12 || n > 0 {
                TcpStream::connect_timeout(&addr, ms(2000))?;
                return Ok(format!("Порт {port} открыт  ·  внешних TCP: {n}"));
            }
        }
        thread::sleep(ms(350))
    }
    bail!("Нет ответа на порту {port}")
}
fn tg_api() -> Result<String> {
    let r = release("tg-ws-proxy")?;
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
fn tool(path: &str, args: &[&str]) -> Result<String> {
    let o = hidden(known(&FOLDERID_ProgramFiles).join(path))
        .current_dir(vault())
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .args(args)
        .output()?;
    ensure!(o.status.success(), "Нет доступа к GitHub");
    Ok(String::from_utf8(o.stdout)?)
}
pub fn launch_update(p: &Path, hash: &str) -> Result<()> {
    verify(&fs::read(p)?, hash)?;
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
const GH: &str = r"GitHub CLI\gh.exe";
fn app_release() -> Result<(String, Option<Value>, bool)> {
    // Public releases do not require a Git client, token, or login.
    let public = get(
        "https://api.github.com/repos/tinipo/happy-zapret/releases/latest",
        4500,
    )
    .and_then(|r| Ok(r.json::<Value>()?));
    let (r, public) = match public {
        Ok(r) => (r, true),
        Err(_) => match tool(
            GH,
            &[
                "api",
                "--hostname",
                "github.com",
                "repos/tinipo/happy-zapret/releases/latest",
            ],
        ) {
            Ok(json) => (serde_json::from_str(&json)?, false),
            Err(_) => {
                let tags = tool(
                    r"Git\cmd\git.exe",
                    &[
                        "ls-remote",
                        "--tags",
                        "--refs",
                        "https://github.com/tinipo/happy-zapret.git",
                    ],
                )
                .context("Нет связи или доступа к приватному репозиторию")?;
                let tag = tags
                    .lines()
                    .filter_map(|s| s.split_once("refs/tags/").map(|x| x.1))
                    .filter(|t| stable_tag(t))
                    .max_by_key(|s| ver(&s[1..]))
                    .context("Нет версий")?;
                return Ok((tag.into(), None, false));
            }
        },
    };
    let tag = r["tag_name"].as_str().context("Нет версии")?;
    ensure!(
        stable_tag(tag) && r["draft"] != true && r["prerelease"] != true,
        "Нет стабильной версии"
    );
    Ok((tag.into(), Some(r), public))
}
pub fn latest_app_tag() -> Result<String> {
    Ok(app_release()?.0)
}
pub fn check_app() -> Result<String> {
    let (tag, r, public) = app_release()?;
    if available(&tag).is_none() {
        return Ok("Установлена актуальная версия".into());
    }
    let Some(r) = r else {
        return Ok(format!("Доступна {tag} · откройте релизы GitHub"));
    };
    let file = "happy-zapret-setup.exe";
    let hash = r["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == file))
        .and_then(|x| x["digest"].as_str())
        .and_then(|x| x.strip_prefix("sha256:"))
        .context("Нет SHA-256")?;
    if ask(&format!("Скачать {tag} с GitHub?")) {
        let d = env::temp_dir().join(format!("happy-{}", stamp()));
        fs::create_dir(&d)?;
        if public {
            let url =
                format!("https://github.com/tinipo/happy-zapret/releases/download/{tag}/{file}");
            atomic(d.join(file), fetch(&url, hash)?)?;
        } else {
            tool(
                GH,
                &[
                    "release",
                    "download",
                    &tag,
                    "--repo",
                    "github.com/tinipo/happy-zapret",
                    "--pattern",
                    file,
                    "--dir",
                    d.to_str().context("Путь")?,
                ],
            )?;
        }
        launch_update(&d.join(file), hash)?;
    }
    Ok(format!("Доступна {tag}"))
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
    let path = home().join("tg-latest.txt");
    let cached = read(&path);
    if !cached.is_empty()
        && fs::metadata(&path)?
            .modified()?
            .elapsed()
            .is_ok_and(|t| t < ms(3600000))
    {
        return Ok(cached);
    }
    let result = tg_api().or_else(|_| -> Result<String> {
        let cl = reqwest::blocking::Client::builder()
            .user_agent("happy-zapret/2")
            .timeout(ms(7000))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let r = cl
            .head("https://github.com/Flowseal/tg-ws-proxy/releases/latest")
            .send()?;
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
    });
    match result {
        Ok(s) => {
            let _ = atomic(path, &s);
            Ok(s)
        }
        Err(_) if !cached.is_empty() => Ok(format!("{cached} (кэш)")),
        e => e,
    }
}
