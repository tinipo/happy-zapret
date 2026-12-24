use super::*;
use windows::{
    core::{Interface, BSTR, PCWSTR},
    Win32::{
        System::{Com::*, TaskScheduler::*, Variant::VARIANT},
        UI::Shell::{IShellLinkW, ShellLink},
    },
};
pub fn sid() -> Result<String> {
    let o = hidden(sys("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    let s = String::from_utf8_lossy(&o.stdout);
    Ok(s.split('"')
        .find(|x| x.starts_with("S-1-") && x[1..].chars().all(|c| c == '-' || c.is_ascii_digit()))
        .context("Нет SID")?
        .into())
}
pub fn safe(p: &Path) -> Result<()> {
    ensure!(
        p.is_absolute() && !p.to_string_lossy().starts_with('\\'),
        "Нужна локальная папка"
    );
    for a in p.ancestors() {
        ensure!(
            fs::symlink_metadata(a)?.file_attributes() & 0x400 == 0,
            "Обнаружена ссылка {}",
            a.display()
        )
    }
    let disk = p.ancestors().last().unwrap();
    ensure!(
        unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(w(disk).as_ptr()) } != 4,
        "Сетевой путь"
    );
    Ok(())
}
fn entries(p: &Path) -> impl Iterator<Item = P> {
    fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
}
fn family(name: &str) -> Option<usize> {
    for (i, prefix) in ["ALT", "EXP", "FAKE TLS AUTO", "FAKE TLS", "SIMPLE FAKE"]
        .iter()
        .enumerate()
    {
        if let Some(tail) = name.strip_prefix(prefix) {
            let digits = if i == 0 || tail.is_empty() {
                tail
            } else if let Some(n) = tail.strip_prefix(" ALT") {
                n
            } else {
                tail
            };
            if digits.bytes().all(|b| b.is_ascii_digit()) {
                return Some(i);
            }
        }
    }
    None
}
pub fn profile_id(s: &str) -> bool {
    s == "GENERAL" || family(s).is_some()
}
pub fn profiles(dir: &Path) -> Vec<String> {
    let mut list: Vec<_> = entries(dir)
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let stem = p.file_name()?.to_str()?.strip_suffix(".bat")?;
            if stem != "general" {
                family(stem.strip_prefix("general (")?.strip_suffix(')')?)?;
            }
            Some(stem.to_owned())
        })
        .collect();
    list.sort_by_cached_key(|s| (family(short(s)).unwrap_or(5), s.len(), s.clone()));
    list
}
pub fn valid(dir: &Path) -> bool {
    !dir.as_os_str().is_empty()
        && ["service.bat", r"bin\winws2.exe", r"bin\WinDivert.dll"]
            .iter()
            .all(|s| dir.join(s).is_file())
        && dir.join("lists").is_dir()
        && dir.join("lua").is_dir()
        && !profiles(dir).is_empty()
}
pub fn discover() -> Vec<P> {
    let mut paths = Vec::new();
    if let Ok(p) = Profile::load() {
        paths.push(p.root)
    }
    for (_, p) in processes("winws2.exe") {
        if let Some(d) = p.ancestors().nth(2) {
            paths.push(d.into())
        }
    }
    let mut seeds = vec![
        home(),
        known(&FOLDERID_Downloads),
        known(&FOLDERID_Desktop),
        known(&FOLDERID_Documents),
        known(&FOLDERID_ProgramFiles),
        env::current_exe().unwrap().parent().unwrap().to_owned(),
    ];
    for letter in 'C'..='Z' {
        let p = P::from(format!("{letter}:\\"));
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(w(&p).as_ptr()) } == 3 {
            seeds.push(p)
        }
    }
    for d in seeds {
        if valid(&d) {
            paths.push(d.clone())
        }
        for sub in entries(&d).filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .to_lowercase()
                .contains("zapret")
                && p.is_dir()
                && safe(p).is_ok()
        }) {
            if valid(&sub) {
                paths.push(sub)
            } else {
                paths.extend(entries(&sub).filter(|p| valid(p)))
            }
        }
    }
    let mut set = std::collections::HashSet::new();
    paths.retain(|p| safe(p).is_ok() && set.insert(p.to_string_lossy().to_lowercase()));
    paths
}
pub fn stage() -> Result<P> {
    let dir = vault().join(format!("build-{:032x}", stamp()));
    fs::create_dir(&dir)?;
    fs::write(dir.join(".managed"), "rust")?;
    Ok(dir.join("zapret"))
}
fn copy(dir: &Path, to: &Path) -> Result<()> {
    safe(dir)?;
    ensure!(valid(dir), "Неполная сборка");
    let a = profiles(dir);
    for sub in ["", "bin", "lists", "lua", "utils"] {
        let dest = to.join(sub);
        fs::create_dir_all(&dest)?;
        let from = dir.join(sub);
        if !from.exists() {
            continue;
        }
        safe(&from)?;
        for p in entries(&from).filter(|p| p.is_file()) {
            let f = p.file_name().unwrap();
            let n = f.to_string_lossy();
            if sub == ""
                && n != "service.bat"
                && !n.starts_with("hosts")
                && !a.iter().any(|a| format!("{a}.bat") == n)
            {
                continue;
            }
            if sub == "utils" && !n.ends_with(".enabled") {
                continue;
            }
            safe(&p)?;
            fs::copy(&p, dest.join(f))?;
        }
    }
    ensure!(valid(to), "Проверьте сборку");
    Ok(())
}
fn prepare(arg: &str, old: &Profile) -> Result<Profile> {
    if arg == "/keep" {
        ensure!(valid(&old.root), "Нет рабочей копии");
        return Ok(old.clone());
    }
    let root = stage()?;
    if arg.is_empty() {
        download_zap(&root, "2.0.0", ZAP_HASH)?
    } else {
        ensure!(ask(&format!("Источник — {arg}\nСкрипты BAT, Lua и файлы bin будут запускаться с правами администратора. Доверяете этой сборке?")),"Импорт отменён");
        copy(Path::new(arg), &root)?
    }
    let a = profiles(&root);
    let alt = [old.alt.as_str(), "general (ALT11)"]
        .into_iter()
        .find(|x| a.iter().any(|y| y == x))
        .unwrap_or(&a[0])
        .to_owned();
    Ok(Profile {
        root,
        alt,
        owned: 0,
    })
}
pub fn import(p: &mut Profile, arg: &str) -> Result<()> {
    let mut q = prepare(arg, p)?;
    let running = active(&p.root)?.is_some();
    p.stop()?;
    let a = q.alt.clone();
    let r = q.start(&a).and_then(|_| q.save());
    if r.is_err() {
        q.stop()?;
        if running {
            p.start(&p.alt.clone())?
        }
    }
    r?;
    q.check()
}
pub fn startup() -> P {
    known(&FOLDERID_Startup).join("happy zapret.lnk")
}
pub fn link(path: P, args: &str) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(PCWSTR(w(exe()).as_ptr()))?;
        l.SetArguments(PCWSTR(w(args).as_ptr()))?;
        l.SetWorkingDirectory(PCWSTR(w(vault()).as_ptr()))?;
        l.SetIconLocation(PCWSTR(w(exe()).as_ptr()), 0)?;
        l.cast::<IPersistFile>()?
            .Save(PCWSTR(w(path).as_ptr()), true)?;
    }
    Ok(())
}
pub fn autostart(on: bool) -> Result<()> {
    if on {
        link(startup(), "/startup")?
    } else if startup().exists() {
        fs::remove_file(startup())?
    }
    Ok(())
}
fn task(job: &str, id: &str) -> String {
    format!("happy zapret - {job} - {id}")
}
fn register(id: &str) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let z = VARIANT::default();
        svc.Connect(&z, &z, &z, &z)?;
        let folder = svc.GetFolder(&BSTR::from("\\"))?;
        for j in ["check", "scan"] {
            let xml = format!(
                r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><Principals><Principal id="User"><UserId>{id}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT20M</ExecutionTimeLimit></Settings><Actions Context="User"><Exec><Command>{}</Command><Arguments>/fixed {j}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions></Task>"#,
                exe().display(),
                vault().display()
            );
            folder.RegisterTask(
                &BSTR::from(task(j, id)),
                &BSTR::from(xml),
                6,
                &VARIANT::from(BSTR::from(id)),
                &z,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::from(BSTR::from(format!(
                    "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;{id})"
                ))),
            )?;
        }
    }
    Ok(())
}
pub fn install(arg: &str) -> Result<()> {
    let id = sid()?;
    fs::create_dir_all(vault())?;
    safe(&vault())?;
    let owner = read(vault().join("ready"));
    ensure!(
        !owner.starts_with("S-") || owner.trim() == id,
        "Установка другого пользователя"
    );
    let p = prepare(arg, &Profile::load().unwrap_or_default())?;
    if arg == "/keep" && legacy_profiles(&p.root) {
        if let Err(e) = restore_profiles(&p.root) {
            log(
                vault().join("service.log"),
                &format!("Профили не дополнены: {e}"),
            );
        }
    }
    let staged = vault().join(format!("{}.tmp", stamp()));
    atomic(staged.clone(), fs::read(env::current_exe()?)?)?;
    register(&id).context("Планировщик Windows")?;
    for name in ["happy zapret.exe", "happy-tray.exe"] {
        for (pid, path) in processes(name) {
            if same(&path, &vault().join(name)) && pid != std::process::id() {
                terminate(pid, &path)?
            }
        }
    }
    let backup = vault().join("happy zapret.exe.previous");
    if exe().exists() {
        safe(&exe())?;
        atomic(backup, fs::read(exe())?)?
    }
    atomic(
        vault().join("happy-tray.exe"),
        include_bytes!(concat!(env!("OUT_DIR"), "/happy-tray.exe")),
    )?;
    fs::rename(staged, exe())?;
    p.save()?;
    atomic(vault().join("ready"), id)
}
pub fn elevate(file: &Path, args: &str) -> Result<()> {
    unsafe {
        let f = w(file);
        let a = w(args);
        let verb = w("runas");
        let d = w(sys(""));
        let mut x: SHELLEXECUTEINFOW = std::mem::zeroed();
        x.cbSize = size_of_val(&x) as _;
        x.fMask = SEE_MASK_NOCLOSEPROCESS;
        x.lpVerb = verb.as_ptr();
        x.lpFile = f.as_ptr();
        x.lpParameters = a.as_ptr();
        x.lpDirectory = d.as_ptr();
        x.nShow = SW_HIDE;
        ensure!(ShellExecuteExW(&mut x) != 0, "Запуск отменён");
        let h = Handle(x.hProcess);
        WaitForSingleObject(h.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(h.0, &mut code);
        ensure!(code == 0, "Операция отменена или завершилась с ошибкой");
        Ok(())
    }
}
pub fn wizard(src: &str, auto: bool, tg: bool) -> Result<()> {
    let mut warn = false;
    if tg && !tgpath().exists() {
        report(15, "Скачиваю TGWSProxy…", "");
        warn = download_tg().is_err()
    }
    report(40, "Настраиваю приложение и задачи Windows…", "");
    elevate(&env::current_exe()?, &format!("/setup \"{src}\""))?;
    for id in [&FOLDERID_Desktop, &FOLDERID_Programs] {
        link(known(id).join("happy zapret.lnk"), "")?
    }
    autostart(auto)?;
    report(
        100,
        if warn {
            "Установлено · не удалось загрузить TGWSProxy"
        } else {
            "happy zapret установлен"
        },
        "",
    );
    Ok(())
}
fn protected_files(p: &Path) -> bool {
    let Ok(list) = fs::read_dir(p) else {
        return true;
    };
    for e in list {
        let Ok(e) = e else { return true };
        if safe(&e.path()).is_err()
            || e.file_name()
                .to_string_lossy()
                .to_lowercase()
                .starts_with("hosts")
            || (e.path().is_dir() && protected_files(&e.path()))
        {
            return true;
        }
    }
    false
}
pub fn cleanup(p: &Profile) -> Result<()> {
    let mut count = 0;
    for d in entries(&vault()) {
        let n = d.file_name().unwrap().to_string_lossy();
        if !n
            .strip_prefix("build-")
            .is_some_and(|x| x.len() == 32 && x.bytes().all(|b| b.is_ascii_hexdigit()))
            || p.root.starts_with(&d)
            || !d.join(".managed").is_file()
            || safe(&d).is_err()
            || protected_files(&d)
        {
            continue;
        }
        let mut from = w(&d);
        from.push(0);
        unsafe {
            let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
            op.wFunc = FO_DELETE;
            op.pFrom = from.as_ptr();
            op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT) as _;
            ensure!(
                SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0,
                "Ошибка корзины"
            )
        }
        count += 1
    }
    report(100, &format!("В корзину перемещено сборок — {count}"), "");
    Ok(())
}
fn running_task(name: &str) -> Result<IRegisteredTask> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let z = VARIANT::default();
        svc.Connect(&z, &z, &z, &z)?;
        Ok(svc
            .GetFolder(&BSTR::from("\\"))?
            .GetTask(&BSTR::from(name))?)
    }
}
pub fn dispatch(job: &str) -> Result<()> {
    let p = vault().join("result.txt");
    let before = fs::metadata(&p).and_then(|x| x.modified()).ok();
    atomic(home().join("mode.txt"), job)?;
    let mut scheduled = None;
    let child = if matches!(
        job,
        "check" | "scan" | "quick" | "pause" | "resume" | "restart"
    ) || profile_id(job)
    {
        let name = task(if job == "check" { "check" } else { "scan" }, &sid()?);
        ensure!(
            hidden(sys("schtasks.exe"))
                .args(["/run", "/tn", &name])
                .status()?
                .success(),
            "Проверьте задачи Windows"
        );
        scheduled = running_task(&name).ok();
        None
    } else {
        let a = job
            .strip_prefix("import:")
            .map(|x| format!("import \"{x}\""))
            .unwrap_or_else(|| job.to_string());
        Some(thread::spawn(move || {
            elevate(&exe(), &format!("/fixed {a}"))
        }))
    };
    let t = Instant::now();
    let mut last = String::new();
    let mut changed = t;
    let mut stopped = false;
    loop {
        thread::sleep(ms(160));
        if fs::metadata(&p).and_then(|x| x.modified()).ok() != before {
            let s = read(&p);
            if !s.is_empty() && s != last {
                let mut l = s.lines();
                let n = l.next().unwrap_or("").parse::<i32>().unwrap_or(1);
                let msg = l.next().unwrap_or("");
                let r = l.next().unwrap_or("");
                report(n, msg, r);
                if n >= 100 || n < 0 {
                    if n == 100 && !r.is_empty() {
                        atomic(home().join("rust-result.txt"), s)?
                    }
                    return Ok(());
                }
                changed = Instant::now();
                stopped = false;
                last = s
            }
        }
        // If a task exits without publishing a final result, never leave a stale progress window.
        if changed.elapsed() > ms(if last.is_empty() { 5000 } else { 2000 }) {
            if let Some(task) = &scheduled {
                let done = unsafe { task.State() }
                    .is_ok_and(|s| s == TASK_STATE_READY || s == TASK_STATE_DISABLED);
                if stopped && done {
                    bail!("Задача завершилась без результата · проверьте журнал")
                }
                stopped = done;
                changed = Instant::now();
            }
        }
        if child.as_ref().is_some_and(|h| h.is_finished()) {
            child.unwrap().join().unwrap()?;
            bail!("Нет результата")
        }
        ensure!(
            t.elapsed() < ms(1260000) && (!last.is_empty() || t.elapsed() < ms(30000)),
            "Планировщик не вернул результат"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_result() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let path = env::temp_dir().join(format!("happy-lock-{}.txt", stamp()));
        fs::write(&path, "46")?;
        let blocker = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)?;
        let unlock = thread::spawn(move || {
            thread::sleep(ms(120));
            drop(blocker)
        });
        atomic(path.clone(), "100")?;
        unlock.join().unwrap();
        assert_eq!(read(&path), "100");
        fs::remove_file(path)?;
        Ok(())
    }
    #[test]
    fn local_import() -> Result<()> {
        let d = env::temp_dir().join(format!("happy-test-{}", stamp()));
        let src = d.join("Тестовая сборка");
        let dst = d.join("copy");
        for name in ["bin", "lua", "utils", "lists"] {
            fs::create_dir_all(src.join(name))?
        }
        for file in [
            "service.bat",
            "bin/winws2.exe",
            "bin/WinDivert.dll",
            "lists/my-user.txt",
            "hosts",
            "lua/test.lua",
            "utils/game.enabled",
            "utils/unrelated.exe",
            "unrelated.txt",
            "general (ALT1 & bad).bat",
        ] {
            fs::write(src.join(file), "test")?
        }
        assert!(!valid(&src));
        for n in ["11", "", "2"] {
            fs::write(src.join(format!("general (ALT{n}).bat")), "fixture")?
        }
        assert_eq!(
            profiles(&src),
            ["general (ALT)", "general (ALT2)", "general (ALT11)"]
        );
        for name in [
            "general",
            "general (EXP)",
            "general (FAKE TLS AUTO ALT4)",
            "general (SIMPLE FAKE ALT2)",
            "general (FAKE TLS & echo)",
            "general (EXP%PATH%)",
            "general (OTHER)",
        ] {
            fs::write(src.join(format!("{name}.bat")), "fixture")?;
        }
        assert_eq!(profiles(&src).len(), 7);
        copy(&src, &dst)?;
        assert_eq!(profiles(&src), profiles(&dst));
        assert!(profiles(&dst).iter().all(|p| profile_id(short(p))));
        assert!(!dst.join("general (FAKE TLS & echo).bat").exists());
        assert!(valid(&dst) && protected_files(&dst));
        assert_eq!(read(dst.join("hosts")), "test");
        assert!(!dst.join("unrelated.txt").exists() && !dst.join("utils/unrelated.exe").exists());
        assert!(dst.join("utils/game.enabled").exists() && dst.join("lists/my-user.txt").exists());
        fs::remove_dir_all(d)?;
        Ok(())
    }
    #[test]
    fn shortcut() -> Result<()> {
        let f = env::temp_dir().join(format!("happy-test-{}.lnk", stamp()));
        link(f.clone(), "/startup")?;
        assert!(f.is_file());
        fs::remove_file(f)?;
        Ok(())
    }
}
