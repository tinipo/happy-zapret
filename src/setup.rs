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
        p.is_absolute()
            && !p.to_string_lossy().starts_with('\\')
            && !p.components().any(|c| c == std::path::Component::ParentDir),
        "Нужна локальная папка"
    );
    let disk = p.ancestors().last().context("Нет корня диска")?;
    ensure!(
        // SAFETY: w produces a live, NUL-terminated drive root for this call.
        unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(w(disk).as_ptr()) } != 4,
        "Сетевой путь"
    );
    // Visit parents before inspecting children under a possible junction.
    for a in p.ancestors().collect::<Vec<_>>().into_iter().rev() {
        ensure!(
            plain(&fs::symlink_metadata(a)?),
            "Обнаружена ссылка {}",
            a.display()
        )
    }
    Ok(())
}
// Discovery is best effort. Importing a selected directory must instead
// propagate both read_dir errors and per-entry errors.
fn directories(p: &Path) -> impl Iterator<Item = P> {
    fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && plain(&m)))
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
fn profile_stem(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".bat")?;
    if stem != "general" {
        family(stem.strip_prefix("general (")?.strip_suffix(')')?)?;
    }
    Some(stem)
}
fn plain(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & 0x400 == 0
}
fn read_profiles(dir: &Path) -> Result<Vec<String>> {
    let mut list = Vec::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let Some(stem) = name.to_str().and_then(profile_stem) else {
            continue;
        };
        let meta = item.metadata()?;
        ensure!(plain(&meta), "Ссылка вместо профиля {stem}");
        if meta.is_file() && meta.len() > 0 {
            list.push(stem.to_owned());
        }
    }
    list.sort_by_cached_key(|s| (family(short(s)).unwrap_or(5), s.len(), s.clone()));
    Ok(list)
}
pub fn profiles(dir: &Path) -> Vec<String> {
    read_profiles(dir).unwrap_or_default()
}
pub(super) fn validated_profiles(dir: &Path) -> Result<Vec<String>> {
    safe(dir)?;
    for sub in ["bin", "lists", "lua", "utils"] {
        let path = dir.join(sub);
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if sub == "utils" && e.kind() == std::io::ErrorKind::NotFound => continue,
            other => other.with_context(|| format!("Нет доступа к {}", path.display()))?,
        };
        ensure!(plain(&meta) && meta.is_dir(), "Проверьте папку {sub}");
    }
    for file in [
        "service.bat",
        r"bin\winws2.exe",
        r"bin\WinDivert.dll",
        r"bin\WinDivert64.sys",
    ] {
        let meta =
            fs::symlink_metadata(dir.join(file)).with_context(|| format!("Нет файла {file}"))?;
        ensure!(
            plain(&meta) && meta.is_file() && meta.len() > 0,
            "Проверьте файл {file}"
        );
    }
    // Check the layout, not the file names or profile count of one release.
    for (sub, suffix) in [("lists", "txt"), ("lua", "lua")] {
        let mut found = false;
        for item in fs::read_dir(dir.join(sub))? {
            let item = item?;
            let meta = item.metadata()?;
            ensure!(plain(&meta), "Ссылка в папке {sub}");
            if meta.is_file()
                && item
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(suffix))
            {
                found = true;
            }
        }
        ensure!(found, "Нет файлов .{suffix} в папке {sub}");
    }
    let list = read_profiles(dir)?;
    ensure!(!list.is_empty(), "Нет поддерживаемых профилей zapret");
    Ok(list)
}
pub fn valid(dir: &Path) -> bool {
    validated_profiles(dir).is_ok()
}
pub fn discover() -> Vec<P> {
    let mut paths = Vec::new();
    if let Ok(p) = Profile::load() {
        paths.push(p.root)
    }
    for (_, p) in processes("winws2.exe") {
        if let Some(d) = p.ancestors().nth(2).filter(|dir| valid(dir)) {
            paths.push(d.into())
        }
    }
    let mut seeds = vec![home()];
    seeds.extend(
        [
            &FOLDERID_Downloads,
            &FOLDERID_Desktop,
            &FOLDERID_Documents,
            &FOLDERID_ProgramFiles,
        ]
        .into_iter()
        .filter_map(|id| known(id).ok()),
    );
    if let Some(dir) = env::current_exe()
        .ok()
        .and_then(|mut p| p.pop().then_some(p))
    {
        seeds.push(dir);
    }
    for letter in 'C'..='Z' {
        let p = P::from(format!("{letter}:\\"));
        // SAFETY: the UTF-16 drive root includes a trailing slash and NUL.
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(w(&p).as_ptr()) } == 3 {
            seeds.push(p)
        }
    }
    for d in seeds {
        if safe(&d).is_err() {
            continue;
        }
        if valid(&d) {
            paths.push(d.clone())
        }
        for sub in directories(&d).filter(|p| {
            p.file_name()
                .is_some_and(|name| name.to_string_lossy().to_lowercase().contains("zapret"))
                && safe(p).is_ok()
        }) {
            if valid(&sub) {
                paths.push(sub)
            } else {
                paths.extend(directories(&sub).filter(|p| valid(p)))
            }
        }
    }
    let mut set = std::collections::HashSet::new();
    paths.retain(|p| set.insert(p.to_string_lossy().to_lowercase()));
    paths
}
pub fn stage(prepare: impl FnOnce(&Path) -> Result<()>) -> Result<P> {
    stage_in(&vault(), prepare)
}
fn stage_in(base: &Path, prepare: impl FnOnce(&Path) -> Result<()>) -> Result<P> {
    safe(base)?;
    let dir = base.join(format!("build-{:032x}", stamp()));
    fs::create_dir(&dir)?;
    let root = dir.join("zapret");
    let prepared = fs::write(dir.join(".managed"), "rust")
        .map_err(anyhow::Error::from)
        .and_then(|_| prepare(&root));
    if let Err(e) = prepared {
        // Only this newly created staging directory has never been activated.
        // Never sweep earlier builds, source folders or the active installation.
        if let Err(cleanup) = safe(&dir).and_then(|_| fs::remove_dir_all(&dir).map_err(Into::into))
        {
            bail!(
                "{e:#} · не удалось убрать временную копию {} ({cleanup})",
                dir.display()
            );
        }
        return Err(e);
    }
    Ok(root)
}
pub(super) fn copy(dir: &Path, to: &Path) -> Result<()> {
    let profiles = validated_profiles(dir)?;
    fs::create_dir(to)?;
    for sub in ["", "bin", "lists", "lua", "utils"] {
        let dest = to.join(sub);
        if !sub.is_empty() {
            fs::create_dir(&dest)?;
        }
        let from = dir.join(sub);
        if sub == "utils" && !from.try_exists()? {
            continue;
        }
        safe(&from)?;
        for item in fs::read_dir(&from)? {
            let item = item?;
            let f = item.file_name();
            let n = f.to_string_lossy();
            if sub.is_empty()
                && !n.eq_ignore_ascii_case("service.bat")
                && !n.to_ascii_lowercase().starts_with("hosts")
                && profile_stem(&n).is_none()
            {
                continue;
            }
            if sub == "utils" && !n.to_ascii_lowercase().ends_with(".enabled") {
                continue;
            }
            let meta = item.metadata()?;
            ensure!(
                plain(&meta),
                "Ссылка вместо файла {}",
                item.path().display()
            );
            if meta.is_file() {
                let path = item.path();
                safe(&path)?;
                fs::copy(&path, dest.join(&f))
                    .with_context(|| format!("Не удалось скопировать {}", path.display()))?;
            }
        }
    }
    ensure!(
        validated_profiles(to)? == profiles,
        "Список профилей изменился при копировании"
    );
    Ok(())
}
fn prepare(arg: &str, old: &Profile) -> Result<Profile> {
    if arg == "/keep" {
        ensure!(
            validated_profiles(&old.root)?.contains(&old.alt),
            "Нет рабочего профиля"
        );
        return Ok(old.clone());
    }
    if !arg.is_empty() {
        ensure!(ask(&format!("Источник — {arg}\nСкрипты BAT, Lua и файлы bin будут запускаться с правами администратора. Доверяете этой сборке?")),"Импорт отменён");
    }
    let root = stage(|root| {
        if arg.is_empty() {
            download_zap(root, "2.0.0", ZAP_HASH)
        } else {
            copy(Path::new(arg), root)
        }
    })?;
    let a = validated_profiles(&root)?;
    let alt = [old.alt.as_str(), "general (ALT11)"]
        .into_iter()
        .find(|x| a.iter().any(|y| y == x))
        .or_else(|| a.first().map(String::as_str))
        .context("Нет доступного профиля")?
        .to_owned();
    Ok(Profile {
        root,
        alt,
        owned: 0,
        guard: None,
    })
}
pub fn import(p: &mut Profile, arg: &str) -> Result<()> {
    let q = prepare(arg, p)?;
    p.activate_staged(q)
}
pub fn startup() -> Result<P> {
    Ok(known(&FOLDERID_Startup)
        .context("Недоступна папка автозагрузки")?
        .join("happy zapret.lnk"))
}
// Every successful CoInitializeEx, including S_FALSE on the UI thread, owns
// one reference. Keep it until the last COM object in this scope is gone.
struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);
impl Apartment {
    fn enter(mode: COINIT) -> Result<Self> {
        // SAFETY: reserved argument is null, one successful init owns one Drop.
        unsafe { CoInitializeEx(None, mode).ok()? };
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this non-Send token stays on its initializing thread.
        unsafe { CoUninitialize() };
    }
}
pub fn link(path: P, args: &str) -> Result<()> {
    // SAFETY: COM stays initialized until the shell link and persistence
    // interfaces drop. The temporary UTF-16 buffers live through each call.
    unsafe {
        let _apartment = Apartment::enter(COINIT_APARTMENTTHREADED)?;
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
    let path = startup()?;
    if on {
        link(path, "/startup")?
    } else if path.try_exists()? {
        fs::remove_file(path)?
    }
    Ok(())
}
fn task(job: &str, id: &str) -> String {
    format!("happy zapret - {job} - {id}")
}
fn register(id: &str) -> Result<()> {
    // SAFETY: local BSTR and VARIANTs outlive each synchronous COM call.
    // The apartment is held for the lifetime of the scheduler interfaces.
    unsafe {
        let _apartment = Apartment::enter(COINIT_APARTMENTTHREADED)?;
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
// Prepare both sides before closing the running UI. Rollback then only needs
// renames, even if the volume fills up while installing an update.
struct InstallPart {
    path: P,
    staged: TemporaryFile,
    previous: Option<TemporaryFile>,
}

fn installed_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(meta) => {
            ensure!(
                plain(&meta) && meta.is_file(),
                "Проверьте файл {}",
                path.display()
            );
            Ok(Some(fs::read(path)?))
        }
    }
}

impl InstallPart {
    fn prepare(path: P, bytes: &[u8]) -> Result<Self> {
        let previous = installed_bytes(&path)?
            .map(|data| TemporaryFile::staged(&path.with_extension("rollback.tmp"), data))
            .transpose()?;
        let staged = TemporaryFile::staged(&path, bytes)?;
        Ok(Self {
            path,
            staged,
            previous,
        })
    }
}

fn restore_part(dest: &Path, previous: Option<TemporaryFile>) -> Result<()> {
    let Some(mut old) = previous else {
        return match fs::remove_file(dest) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        };
    };
    if let Err(error) = old.try_publish(dest) {
        // Never discard the only remaining copy if the target is locked.
        // Relinquish cleanup ownership and show its exact path to the user.
        let backup = std::mem::take(&mut old.0);
        if backup.try_exists()? {
            bail!("{error} · сохранена копия {}", backup.display());
        }
        return Err(error);
    }
    Ok(())
}

fn publish_install(parts: Vec<InstallPart>) -> Result<()> {
    let mut committed: Vec<(P, Option<TemporaryFile>)> = Vec::new();
    for InstallPart {
        path,
        staged,
        previous,
    } in parts
    {
        if let Err(e) = staged.publish(&path) {
            let mut failed = Vec::new();
            for (dest, saved) in committed.into_iter().rev() {
                if let Err(restore) = restore_part(&dest, saved) {
                    failed.push(format!("{} ({restore})", dest.display()));
                }
            }
            let message = format!("Не удалось установить {} ({e})", path.display());
            ensure!(
                failed.is_empty(),
                "{message} · ошибка восстановления {}",
                failed.join(", ")
            );
            bail!("{message}");
        }
        committed.push((path, previous));
    }
    Ok(())
}

pub fn install(arg: &str) -> Result<()> {
    let id = sid()?;
    fs::create_dir_all(vault())?;
    safe(&vault())?;
    let ready = vault().join("ready");
    let owner = String::from_utf8(installed_bytes(&ready)?.unwrap_or_default())
        .context("Не удалось проверить владельца установки")?;
    let owner = owner.trim().trim_start_matches('\u{feff}');
    ensure!(
        !owner.starts_with("S-") || owner == id,
        "Установка другого пользователя"
    );
    let p = prepare(arg, &Profile::load().unwrap_or_default())?;
    let mut parts = Vec::with_capacity(4);
    let binary = InstallPart::prepare(exe(), &fs::read(env::current_exe()?)?)?;
    if let Some(old) = &binary.previous {
        atomic(vault().join("happy zapret.exe.previous"), fs::read(&old.0)?)?;
    }
    parts.push(InstallPart::prepare(
        vault().join("happy-tray.exe"),
        include_bytes!(concat!(env!("OUT_DIR"), "/happy-tray.exe")),
    )?);
    parts.push(binary);
    if arg != "/keep" {
        let active = format!("{}\r\n{}\r\n", p.root.display(), p.alt);
        parts.push(InstallPart::prepare(
            vault().join("active.txt"),
            active.as_bytes(),
        )?);
    }
    parts.push(InstallPart::prepare(ready, id.as_bytes())?);
    register(&id).context("Планировщик Windows")?;
    for name in ["happy zapret.exe", "happy-tray.exe"] {
        for (pid, path) in processes(name) {
            if same(&path, &vault().join(name)) && pid != std::process::id() {
                terminate(pid, &path)?
            }
        }
    }
    publish_install(parts)
}
pub fn elevate(file: &Path, args: &str) -> Result<()> {
    // SAFETY: the structure is zero-initialized and all referenced buffers
    // outlive ShellExecuteExW. A non-null returned process handle is owned.
    unsafe {
        let f = w(file);
        let a = w(args);
        let verb = w("runas");
        let d = w(sys(""));
        let mut x: SHELLEXECUTEINFOW = std::mem::zeroed();
        x.cbSize = u32::try_from(size_of_val(&x))?;
        x.fMask = SEE_MASK_NOCLOSEPROCESS;
        x.lpVerb = verb.as_ptr();
        x.lpFile = f.as_ptr();
        x.lpParameters = a.as_ptr();
        x.lpDirectory = d.as_ptr();
        x.nShow = SW_HIDE;
        ensure!(ShellExecuteExW(&mut x) != 0, "Запуск отменён");
        let h = Handle(x.hProcess);
        ensure!(
            !h.0.is_null()
                && h.0 != INVALID_HANDLE_VALUE
                && WaitForSingleObject(h.0, INFINITE) == WAIT_OBJECT_0,
            "Не удалось дождаться подтверждения Windows"
        );
        let mut code = 0;
        ensure!(
            GetExitCodeProcess(h.0, &mut code) != 0,
            "Не удалось получить результат операции"
        );
        ensure!(code == 0, "Операция отменена или завершилась с ошибкой");
        Ok(())
    }
}
pub fn wizard(src: &str, auto: bool, tg: bool) -> Result<()> {
    let links = [
        known(&FOLDERID_Desktop).context("Недоступен рабочий стол")?,
        known(&FOLDERID_Programs).context("Недоступна папка меню Пуск")?,
    ];
    startup()?;
    let mut warn = false;
    if tg && !tgpath().exists() {
        report(15, "Скачиваю TGWSProxy…", "");
        warn = download_tg().is_err()
    }
    report(40, "Настраиваю приложение и задачи Windows…", "");
    elevate(&env::current_exe()?, &format!("/setup \"{src}\""))?;
    for folder in links {
        link(folder.join("happy zapret.lnk"), "")?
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
#[cfg(test)]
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
struct ScheduledTask {
    task: IRegisteredTask,
    _apartment: Apartment,
}
impl ScheduledTask {
    fn state(&self) -> windows_core::Result<TASK_STATE> {
        // SAFETY: the task owns a COM reference and its apartment is alive.
        unsafe { self.task.State() }
    }
}
fn running_task(name: &str) -> Result<ScheduledTask> {
    // SAFETY: apartment outlives the COM calls and moves into ScheduledTask,
    // whose fields drop the task reference before the apartment.
    unsafe {
        let apartment = Apartment::enter(COINIT_MULTITHREADED)?;
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let z = VARIANT::default();
        svc.Connect(&z, &z, &z, &z)?;
        let task = svc
            .GetFolder(&BSTR::from("\\"))?
            .GetTask(&BSTR::from(name))?;
        Ok(ScheduledTask {
            task,
            _apartment: apartment,
        })
    }
}
#[cfg(feature = "terminal")]
#[path = "restore_legacy.rs"]
mod restore_legacy;
#[cfg(feature = "terminal")]
pub(crate) use restore_legacy::dispatch_search;
pub fn dispatch(job: &str) -> Result<()> {
    // Historical callers process the final report via STATUS, including
    // restore_legacy, which inspects a failed rollback separately.
    dispatch_result(job).map(|_| ())
}
fn report_stamp(path: &Path) -> Result<Option<SystemTime>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(meta) => {
            ensure!(plain(&meta) && meta.is_file(), "Проверьте файл результата");
            Ok(Some(meta.modified()?))
        }
    }
}

fn parse_report(text: &str) -> Result<(i32, &str, &str)> {
    let mut lines = text.lines();
    let number = lines
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|n| (-1..=100).contains(n))
        .context("Неверный код результата")?;
    let msg = lines
        .next()
        .filter(|s| !s.trim().is_empty())
        .context("Нет сообщения о результате")?;
    Ok((number, msg, lines.next().unwrap_or_default()))
}

pub(super) fn dispatch_result(request: &str) -> Result<(i32, String)> {
    let id = sid()?;
    job_gate::dispatch(&job_gate::name(&id), || dispatch_owned(request, &id))
}

fn dispatch_owned(request: &str, id: &str) -> Result<(i32, String)> {
    cancelled()?;
    let (job, _) = search::worker_mode(request)?;
    let p = vault().join("result.txt");
    let before = job_gate::exclusive(&job_gate::name(id), 0, || {
        let before = report_stamp(&p)?;
        atomic(home().join("mode.txt"), request)?;
        Ok(before)
    })?;
    let mut scheduled = None;
    let mut child = if matches!(
        job,
        "watch"
            | "accept"
            | "check"
            | "scan"
            | "connected"
            | "current"
            | "clear_pool"
            | "quick"
            | "pause"
            | "resume"
            | "restart"
    ) || profile_id(job)
    {
        let name = task(if job == "check" { "check" } else { "scan" }, id);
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
        // Check completion before opening result.txt. The child can publish
        // between a progress read and a subsequent is_finished() call.
        let exited = child
            .take_if(|handle| handle.is_finished())
            .map(thread::JoinHandle::join)
            .transpose()
            .map_err(|_| anyhow::anyhow!("Ошибка потока установки"))?;
        if report_stamp(&p)?.is_some_and(|stamp| Some(stamp) != before) {
            let s = read(&p);
            if !s.is_empty() && s != last {
                let (n, msg, r) = parse_report(&s)?;
                if !(0..100).contains(&n) {
                    if child.is_some() {
                        ensure!(t.elapsed() < ms(1260000), "Операция не завершилась");
                        continue;
                    }
                    if let (100, Some(Err(error))) = (n, &exited) {
                        bail!("{error:#}");
                    }
                }
                // Wait for the worker to finish cleanup. Do not mask cancellation
                // with late progress from a probe that was already running.
                if !(0..98).contains(&n) || cancelled().is_ok() {
                    report(n, msg, r);
                }
                if !(0..100).contains(&n) {
                    if n == 100 && !r.is_empty() {
                        atomic(home().join("rust-result.txt"), &s)?
                    }
                    return Ok((n, msg.to_owned()));
                }
                changed = Instant::now();
                stopped = false;
                last = s
            }
        }
        // If a task exits without publishing a final result, never leave a stale progress window.
        if changed.elapsed() > ms(if last.is_empty() { 5000 } else { 2000 }) {
            if let Some(task) = &scheduled {
                let done = task
                    .state()
                    .is_ok_and(|s| s == TASK_STATE_READY || s == TASK_STATE_DISABLED);
                if stopped && done {
                    bail!("Задача завершилась без результата · проверьте журнал")
                }
                stopped = done;
                changed = Instant::now();
            }
        }
        if let Some(result) = exited {
            result?;
            bail!("Нет результата")
        }
        // A user may still be reading the elevation prompt. The 30s
        // scheduler startup timeout does not apply to a live installer.
        ensure!(
            t.elapsed() < ms(1260000)
                && (child.is_some() || !last.is_empty() || t.elapsed() < ms(30000)),
            "Операция не вернула результат"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_report_requires_a_valid_status_and_message() {
        assert_eq!(
            parse_report("100\r\nготово\r\nданные\r\n").unwrap(),
            (100, "готово", "данные")
        );
        assert_eq!(parse_report("-1\nотмена\n").unwrap(), (-1, "отмена", ""));
        for invalid in [
            "",
            "100",
            "100\n \n",
            "101\nготово",
            "-2\nготово",
            "x\nготово",
        ] {
            assert!(parse_report(invalid).is_err());
        }
    }

    #[test]
    fn failed_install_restore_preserves_the_only_remaining_copy() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-recover-{}", stamp()));
        fs::create_dir(&dir)?;
        let missing = dir.join("absent").join("active.txt");
        let staged = TemporaryFile::staged(&dir.join("old.txt"), "saved")?;
        let backup = staged.0.clone();
        let error = restore_part(&missing, Some(staged)).unwrap_err();
        assert!(error.to_string().contains(&backup.display().to_string()));
        assert_eq!(fs::read(&backup)?, b"saved");
        restore_part(&missing, None)?;
        fs::remove_file(backup)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn staged_install_rolls_back_replacements_and_new_files_on_each_failure() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-install-{}", stamp()));
        fs::create_dir(&dir)?;
        let paths = ["tray", "app", "active", "ready"].map(|s| dir.join(s));
        fs::write(&paths[1], "app-old")?;
        fs::write(&paths[2], "active-old")?;
        assert!(InstallPart::prepare(dir.clone(), b"no").is_err());
        let prepared = || {
            paths
                .iter()
                .map(|p| InstallPart::prepare(p.clone(), b"new"))
                .collect::<Result<Vec<_>>>()
        };
        for fail in 0..paths.len() {
            let parts = prepared()?;
            fs::remove_file(&parts[fail].staged.0)?;
            assert!(publish_install(parts).is_err());
            assert_eq!(fs::read(&paths[1])?, b"app-old");
            assert_eq!(fs::read(&paths[2])?, b"active-old");
            assert_eq!(fs::read_dir(&dir)?.count(), 2);
        }
        publish_install(prepared()?)?;
        assert_eq!(fs::read_dir(&dir)?.count(), paths.len());
        for path in &paths {
            assert_eq!(fs::read(path)?, b"new");
        }
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn nested_apartment_leaves_thread_reusable() {
        thread::spawn(|| {
            {
                let _outer = Apartment::enter(COINIT_APARTMENTTHREADED).unwrap();
                let inner = Apartment::enter(COINIT_APARTMENTTHREADED).unwrap();
                drop(inner);
                assert!(Apartment::enter(COINIT_MULTITHREADED).is_err());
            }
            let _other = Apartment::enter(COINIT_MULTITHREADED).unwrap();
        })
        .join()
        .unwrap();
    }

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
    fn failed_writes_only_remove_owned_files() -> Result<()> {
        let dir = env::temp_dir().join(format!("happy-write-{}", stamp()));
        fs::create_dir(&dir)?;
        let saved = dir.join("old.txt");
        fs::write(&saved, "original")?;
        assert!(TemporaryFile::create(saved.clone(), |_| Ok(())).is_err());
        assert_eq!(fs::read(&saved)?, b"original");

        let temp = dir.join("partial.tmp");
        let failure = TemporaryFile::create(temp.clone(), |file| {
            file.write_all(b"partial")?;
            Err(std::io::Error::other("simulated write error"))
        });
        assert!(failure.is_err());
        assert!(!temp.try_exists()?);
        let staged = TemporaryFile::staged(&saved, b"new data")?;
        assert!(staged.publish(&dir.join("absent").join("new.txt")).is_err());
        assert_eq!(fs::read_dir(&dir)?.count(), 1);
        assert_eq!(fs::read(&saved)?, b"original");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn failed_preparation_preserves_other_folders() -> Result<()> {
        let dir = env::temp_dir().join(format!("happy-prep-{}", stamp()));
        fs::create_dir(&dir)?;
        let keep = dir.join("build-existing");
        fs::create_dir(&keep)?;
        fs::write(keep.join(".managed"), "rust")?;
        let failure = stage_in(&dir, |root| {
            fs::create_dir(root)?;
            fs::write(root.join("partial.txt"), "test")?;
            bail!("simulated import error")
        });
        assert_eq!(failure.unwrap_err().to_string(), "simulated import error");
        assert_eq!(fs::read_dir(&dir)?.count(), 1);
        assert_eq!(fs::read(keep.join(".managed"))?, b"rust");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn local_import() -> Result<()> {
        let d = env::temp_dir().join(format!("happy-import-{}", stamp()));
        let src = d.join("Тестовая сборка");
        let dst = d.join("copy");
        for name in ["bin", "lua", "utils", "lists"] {
            fs::create_dir_all(src.join(name))?
        }
        for file in [
            "service.bat",
            "bin/winws2.exe",
            "bin/WinDivert.dll",
            "bin/WinDivert64.sys",
            "lists/my-user.txt",
            "hosts",
            "lua/test.lua",
            "utils/game.enabled",
            "utils/youtube_ws.enabled",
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
        assert!(valid(&src));
        for missing in ["bin/WinDivert64.sys", "lua/test.lua", "lists/my-user.txt"] {
            fs::remove_file(src.join(missing))?;
            assert!(!valid(&src));
            assert!(copy(&src, &dst).is_err());
            assert!(!dst.try_exists()?);
            fs::write(src.join(missing), "test")?;
        }
        fs::write(src.join("bin/winws2.exe"), "")?;
        assert!(!valid(&src));
        fs::write(src.join("bin/winws2.exe"), "test")?;
        let custom = b"custom\r\nprofile\r\n";
        fs::write(src.join("general (ALT11).bat"), custom)?;
        fs::write(src.join("probe-times.json"), "legacy")?;
        copy(&src, &dst)?;
        assert_eq!(fs::read(src.join("general (ALT11).bat"))?, custom);
        assert_eq!(fs::read(dst.join("general (ALT11).bat"))?, custom);
        assert_eq!(fs::read(src.join("probe-times.json"))?, b"legacy");
        assert!(!dst.join("probe-times.json").try_exists()?);
        assert_eq!(fs::read(dst.join("utils/youtube_ws.enabled"))?, b"test");
        let old = Profile {
            root: dst.clone(),
            alt: "general (ALT11)".into(),
            ..Default::default()
        };
        let kept = prepare("/keep", &old)?;
        assert_eq!(kept.root, old.root);
        assert_eq!(kept.alt, old.alt);
        assert!(copy(&src, &dst).is_err());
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
