#![windows_subsystem = "windows"]
use anyhow::{bail, ensure, Context, Result};
use std::{
    env, fs,
    io::Write,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf as P},
    process::Command,
    ptr::{null, null_mut},
    sync::{LazyLock, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Com::CoTaskMemFree, Diagnostics::ToolHelp::*, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};
mod cancel;
mod isolate;
mod login;
mod pool;
mod recovery;
mod route;
#[cfg(test)]
mod scaling;
mod search;
mod startup;
mod support;
use pool::Pool;
mod bench;
mod diagnostics;
use bench::*;
mod setup;
use setup::*;
mod net;
use net::*;
mod ui;
const NAME: &str = "happy zapret";
const VERSION: &str = env!("CARGO_PKG_VERSION");
fn w(t: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    t.as_ref().encode_wide().chain([0]).collect()
}
fn string(a: &[u16]) -> String {
    String::from_utf16_lossy(a.split(|i| *i == 0).next().unwrap())
}
fn known(id: &windows_sys::core::GUID) -> P {
    unsafe {
        let mut p = null_mut();
        assert_eq!(SHGetKnownFolderPath(id, 0, null_mut(), &mut p), 0);
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1
        }
        let s = string(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p.cast());
        P::from(s)
    }
}
#[cfg(test)]
static LAB_STATE: std::sync::OnceLock<P> = std::sync::OnceLock::new();
fn vault() -> P {
    #[cfg(test)]
    if let Some(dir) = LAB_STATE.get() {
        return dir.clone();
    }
    known(&FOLDERID_ProgramFiles).join(NAME)
}
fn exe() -> P {
    vault().join("happy zapret.exe")
}
fn home() -> P {
    known(&FOLDERID_LocalAppData).join("Zapret Watch")
}
fn sys(s: &str) -> P {
    known(&FOLDERID_System).join(s)
}
fn hidden(path: impl AsRef<Path>) -> Command {
    let mut c = Command::new(path.as_ref());
    c.creation_flags(0x08000000);
    c
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn clock() -> String {
    let mut t = SYSTEMTIME::default();
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!(
        "{:02}.{:02} {:02}:{:02}:{:02}",
        t.wDay, t.wMonth, t.wHour, t.wMinute, t.wSecond
    )
}
fn read(p: impl AsRef<Path>) -> String {
    String::from_utf8_lossy(&fs::read(p).unwrap_or_default())
        .trim_start_matches('\u{feff}')
        .to_owned()
}
fn atomic(p: P, s: impl AsRef<[u8]>) -> Result<()> {
    let f = p.with_extension(format!("{}.tmp", stamp()));
    let mut out = fs::File::create_new(&f)?;
    out.write_all(s.as_ref())?;
    drop(out);
    // A reader without FILE_SHARE_DELETE can transiently block replacement on Windows.
    for delay in [10, 20, 40, 80, 160, 320, 640, 0] {
        match fs::rename(&f, &p) {
            Ok(()) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && delay != 0 => {
                thread::sleep(ms(delay))
            }
            Err(e) => {
                let _ = fs::remove_file(&f);
                return Err(e.into());
            }
        }
    }
    unreachable!()
}
fn log(p: P, s: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{}  {s}", clock());
    }
}
fn caption(s: &str) -> String {
    // Keep literal profile names (including compound names), paths and URLs intact.
    if s.contains('\\') || s.contains("://") {
        return s.to_owned();
    }
    let mut result = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        let mut len = 0;
        if rest.starts_with(['A', 'E', 'F', 'S', 'G']) {
            for (i, c) in rest.char_indices() {
                if !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ') {
                    break;
                }
                let word = &rest[..i + 1];
                if profile_id(word) && !rest[i + 1..].starts_with(char::is_alphanumeric) {
                    len = i + 1;
                }
                if i >= 40 {
                    break;
                }
            }
        }
        if len > 0 {
            result.push_str(&rest[..len]);
            rest = &rest[len..];
        } else {
            let c = rest.chars().next().unwrap();
            result.extend(c.to_lowercase());
            rest = &rest[c.len_utf8()..];
        }
    }
    if result.contains("ctrl + alt + l") {
        result = result.replace("ctrl + alt + l", "ctrl + alt + L");
    }
    result
}
#[test]
fn captions() {
    assert_eq!(
        caption("Профиль FAKE TLS AUTO ALT3 · YouTube · HTTPS"),
        "профиль FAKE TLS AUTO ALT3 · youtube · https"
    );
    assert_eq!(caption("GENERAL •"), "GENERAL •");
    assert_eq!(caption("Проверить ALT12?"), "проверить ALT12?");
}
fn ask(s: &str) -> bool {
    unsafe {
        MessageBoxW(
            null_mut(),
            w(caption(s)).as_ptr(),
            w(NAME).as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        ) == IDYES
    }
}
fn alert(s: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            w(caption(s)).as_ptr(),
            w(NAME).as_ptr(),
            MB_OK | MB_SETFOREGROUND,
        );
    }
}
fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                CloseHandle(self.0);
            }
        }
    }
}
fn processes(name: &str) -> Vec<(u32, P)> {
    process_snapshot(name, false).unwrap_or_default()
}

// A process can exit between taking a Toolhelp snapshot and reading the image.
// An inaccessible image is never evidence that a different copy is running.
fn process_snapshot(name: &str, strict: bool) -> Result<Vec<(u32, P)>> {
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if snap.0 == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error()).context("нет снимка процессов");
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as _;
        let mut more = Process32FirstW(snap.0, &mut e);
        let mut list = vec![];
        while more != 0 {
            if string(&e.szExeFile).eq_ignore_ascii_case(name) {
                let p = Handle(OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    e.th32ProcessID,
                ));
                let mut b = [0; 4096];
                let mut len = b.len() as u32;
                if p.0.is_null()
                    || QueryFullProcessImageNameW(p.0, 0, b.as_mut_ptr(), &mut len) == 0
                {
                    if strict {
                        return Err(std::io::Error::last_os_error()).with_context(|| {
                            format!("не удалось проверить {name} · PID {}", e.th32ProcessID)
                        });
                    }
                    len = 0;
                }
                list.push((e.th32ProcessID, P::from(string(&b[..len as usize]))));
            }
            more = Process32NextW(snap.0, &mut e);
        }
        if strict && GetLastError() != ERROR_NO_MORE_FILES {
            return Err(std::io::Error::last_os_error()).context("неполный снимок процессов");
        }
        Ok(list)
    }
}
fn terminate(pid: u32, path: &Path) -> Result<()> {
    terminate_known(pid, path, None)
}
fn terminate_known(pid: u32, path: &Path, identity: Option<&str>) -> Result<()> {
    unsafe {
        let h = Handle(OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | 0x100000,
            0,
            pid,
        ));
        let mut b = [0; 4096];
        let mut n = 4096;
        ensure!(
            QueryFullProcessImageNameW(h.0, 0, b.as_mut_ptr(), &mut n) != 0
                && same(&P::from(string(&b)), path),
            "Процесс изменился"
        );
        if let Some(expected) = identity {
            ensure!(
                isolate::handle_identity(pid, h.0)? == expected,
                "процесс изменился"
            );
        }
        ensure!(
            TerminateProcess(h.0, 0) != 0 && WaitForSingleObject(h.0, 4500) == 0,
            "Не удалось остановить процесс"
        );
        Ok(())
    }
}
fn title(pid: u32) -> String {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> i32 {
        let (pid, s) = &mut *(l as *mut (u32, String));
        let mut p = 0;
        GetWindowThreadProcessId(h, &mut p);
        if p == *pid {
            let mut b = [0; 512];
            GetWindowTextW(h, b.as_mut_ptr(), 512);
            let t = string(&b);
            if t.contains("general") {
                *s = t;
                return 0;
            }
        }
        1
    }
    let mut pair = (pid, String::new());
    unsafe {
        EnumWindows(Some(cb), &mut pair as *mut _ as _);
    }
    pair.1
}
fn short(s: &str) -> &str {
    if s == "general" {
        return "GENERAL";
    }
    s.strip_prefix("general (")
        .unwrap_or(s)
        .trim_end_matches(')')
}
fn active(root: &Path) -> Result<Option<u32>> {
    let (list, legacy) = recovery::stable_snapshot(|| {
        Ok((
            process_snapshot("winws2.exe", true)?,
            process_snapshot("winws.exe", true)?,
        ))
    })?;
    ensure!(
        list.len() <= 1 && legacy.is_empty(),
        "Работает другой zapret"
    );
    if let Some((id, p)) = list.first() {
        ensure!(
            same(p, &root.join(r"bin\winws2.exe")),
            "Запущена другая копия zapret"
        );
        Ok(Some(*id))
    } else {
        Ok(None)
    }
}
fn cancelled() -> Result<()> {
    cancel::USER.check()
}

static FIXED: LazyLock<bool> = LazyLock::new(|| env::args().nth(1).as_deref() == Some("/fixed"));
static STATUS: Mutex<String> = Mutex::new(String::new());
fn report(n: i32, msg: &str, row: &str) {
    let msg = msg.replace(['\r', '\n'], " ");
    let out = format!("{n}\n{msg}\n{row}\n{}", clock());
    #[cfg(test)]
    if let Some(dir) = LAB_STATE.get() {
        log(dir.join("steps.log"), &msg);
    }
    if *FIXED {
        log(vault().join("service.log"), &msg);
        if let Err(err) = atomic(vault().join("result.txt"), out) {
            log(
                vault().join("service.log"),
                &format!("Ошибка записи результата: {err}"),
            );
        }
    } else {
        if !cfg!(test) {
            log(home().join("watch.log"), &msg);
        }
        *STATUS.lock().unwrap() = out;
    }
}
#[derive(Clone, Default)]
struct Profile {
    root: P,
    alt: String,
    owned: u32,
    guard: Option<recovery::Guard>,
}
impl Profile {
    fn load() -> Result<Self> {
        let s = read(vault().join("active.txt"));
        let mut l = s.lines();
        let root = P::from(l.next().unwrap_or(""));
        let alt = l.next().unwrap_or("").to_string();
        ensure!(
            root.starts_with(vault())
                && root
                    .components()
                    .all(|c| c != std::path::Component::ParentDir)
                && valid(&root)
                && profiles(&root).contains(&alt),
            "Проверьте папку zapret"
        );
        safe(&root)?;
        Ok(Self {
            root,
            alt,
            owned: 0,
            guard: None,
        })
    }
    fn save(&self) -> Result<()> {
        atomic(
            vault().join("active.txt"),
            format!("{}\r\n{}\r\n", self.root.display(), self.alt),
        )
    }
    fn detect(&mut self) -> Result<()> {
        if let Some(id) = active(&self.root)? {
            let t = title(id);
            if let Some(a) = profiles(&self.root).into_iter().find(|a| t.ends_with(a)) {
                self.alt = a
            } else {
                ensure!(t.is_empty(), "Профиль изменён извне")
            }
        }
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        let current = active(&self.root)?;
        if let Some(guard) = &self.guard {
            cancelled()?;
            guard.check(current.map(isolate::identity).transpose()?.as_deref())?;
        }
        if let Some(id) = current {
            ensure!(
                id == self.owned || isolate::managed(id) || title(id).ends_with(&self.alt),
                "Профиль изменён извне"
            );
            let identity = self.guard.as_ref().and_then(|g| g.expected.as_deref());
            terminate_known(id, &self.root.join(r"bin\winws2.exe"), identity)?;
            if let Some(guard) = &mut self.guard {
                guard.touched = true;
                guard.expected = None;
            }
            self.owned = 0;
        }
        Ok(())
    }
    fn start(&mut self, a: &str) -> Result<()> {
        self.launch_profile(a, true)
    }
    fn prepare_start(&mut self, a: &str) -> Result<()> {
        ensure!(
            profiles(&self.root).iter().any(|x| x == a) && active(&self.root)?.is_none(),
            "Профиль недоступен или zapret уже работает"
        );
        if let Some(guard) = &self.guard {
            cancelled()?;
            guard.check(None)?
        }
        self.alt = a.to_owned();
        Ok(())
    }
    fn launch_profile(&mut self, a: &str, isolate_main: bool) -> Result<()> {
        self.prepare_start(a)?;
        if isolate_main {
            let attempt = isolate::launcher(&self.root, a).and_then(|launch| {
                if launch.1.is_none() {
                    return Ok(false);
                }
                self.spawn_profile(&launch)?;
                Ok(true)
            });
            match attempt {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(e) if e.is::<cancel::Cancelled>() => return Err(e),
                Err(e) if active(&self.root)?.is_none() => {
                    log(
                        vault().join("service.log"),
                        &format!("{} · ошибка изоляции: {e:#} · штатный запуск", short(a)),
                    );
                }
                Err(e) => return Err(e),
            }
        }
        // The unmodified BAT is also the recovery path if the driver rejects a filter.
        self.spawn_profile(&isolate::Launcher(a.into(), None))
            .with_context(|| format!("не запущен {}", short(a)))
    }
    fn spawn_profile(&mut self, launch: &isolate::Launcher) -> Result<()> {
        // A newly started process can exit while the previous driver handle
        // is being released. Never retry a live, replaced or unknown process.
        for delay in [250, 750] {
            match self.spawn_once(launch) {
                Err(e) if e.is::<isolate::StartupFailure>() && active(&self.root)?.is_none() => {
                    log(
                        vault().join("service.log"),
                        &format!("{e:#} · повтор через {delay} мс"),
                    );
                    if self.guard.is_some() {
                        cancel::USER.wait(ms(delay))?
                    } else {
                        thread::sleep(ms(delay))
                    }
                    ensure!(active(&self.root)?.is_none(), "профиль изменён извне");
                }
                result => return result,
            }
        }
        self.spawn_once(launch)
    }
    fn spawn_once(&mut self, launch: &isolate::Launcher) -> Result<()> {
        if self.guard.is_some() {
            cancelled()?
        }
        let token = self.guard.as_ref().map(|_| &*cancel::USER);
        let mut cmd = startup::Launch::spawn(
            hidden(sys("cmd.exe"))
                .current_dir(&self.root)
                .env("NO_UPDATE_CHECK", "1")
                .args(["/d", "/c"])
                .raw_arg(format!("\"\"{}.bat\"\"", launch.0)),
        )?;
        cmd.wait(token, ms(12500))?;
        let begin = Instant::now();
        let pid = loop {
            if let Some(t) = token {
                t.check()?
            }
            if let Some(id) = active(&self.root)? {
                break id;
            }
            if begin.elapsed() >= ms(2500) {
                return Err(isolate::StartupFailure(format!(
                    "{} · процесс не запустился",
                    short(&self.alt)
                ))
                .into());
            }
            thread::sleep(ms(25))
        };
        cmd.check(pid)?;
        let identity = isolate::identity(pid)?;
        if let Some(t) = token {
            t.wait(ms(350))?
        } else {
            thread::sleep(ms(350))
        }
        match active(&self.root)? {
            Some(id) => ensure!(
                id == pid && isolate::identity(id)? == identity,
                "профиль изменён извне"
            ),
            None => {
                return Err(isolate::StartupFailure(format!(
                    "{} · процесс завершился при запуске",
                    short(&self.alt)
                ))
                .into())
            }
        }
        if launch.1.is_some() {
            atomic(vault().join("isolated.pid"), &identity)?
        }
        if let Some(t) = token {
            t.check()?
        }
        cmd.commit()?;
        self.owned = pid;
        if let Some(guard) = &mut self.guard {
            guard.touched = true;
            guard.expected = Some(identity);
        }
        Ok(())
    }
    fn complete(&self, s: &Series, msg: &str) -> Result<()> {
        cancelled()?;
        let pid = active(&self.root)?.context("zapret остановлен")?;
        if let Some(guard) = &self.guard {
            guard.check(Some(&isolate::identity(pid)?))?
        }
        cancelled()?;
        self.save()?;
        report(
            100,
            &format!("{} · {msg}", short(&self.alt)),
            &row(&self.alt, s),
        );
        Ok(())
    }
    fn current_only(&mut self) -> Result<()> {
        let pid = active(&self.root)?.context("zapret остановлен · возобновите в трее")?;
        let id = isolate::identity(pid)?;
        let s = measure(&self.alt, 5, 4, 90)?;
        cancelled()?;
        ensure!(
            active(&self.root)? == Some(pid) && isolate::identity(pid)? == id,
            "профиль изменился во время проверки"
        );
        self.complete(&s, grade(&s))
    }
    fn check(&mut self) -> Result<()> {
        self.check_profile(false)
    }
    fn check_profile(&mut self, login: bool) -> Result<()> {
        let a = self.alt.clone();
        let launch = Instant::now();
        let started = if active(&self.root)?.is_none() {
            report(3, "Запускаю zapret", "");
            self.start(&a).is_ok()
        } else {
            true
        };
        cancelled()?;
        if login {
            if started {
                log(vault().join("service.log"), &format!(
                    "автозапуск · процесс профиля подтверждён за {} мс",
                    launch.elapsed().as_millis()
                ));
            }
            login::await_link(network_available, |d| cancel::USER.wait(d), || {
                report(3, "Ожидаю сеть для проверки", "")
            })?;
            cancelled()?;
        }
        if !started {
            if login {
                let available = online();
                cancelled()?;
                ensure!(available, "Сеть недоступна · профиль сохранён");
            }
            return self.run_search("scan", search::Settings::load().width);
        }
        for i in 0..2 {
            let s = measure(&a, 5, 4 + 47 * i, 42)?;
            if score(&s) >= 0
                && active(&self.root)?.is_some()
                && (i == 1 || s[3..5].iter().all(|v| !v.contains(&-1)))
            {
                return self.complete(
                    &s,
                    if s[3..5].iter().any(|v| v.contains(&-1)) {
                        "Сбои CDN · см. детали"
                    } else if s[2].contains(&-1) {
                        "Сбои Cloudflare"
                    } else {
                        "Все тесты пройдены"
                    },
                );
            }
            if i == 0 {
                report(48, "Ошибка подключения · повторяю проверку", "");
                cancel::USER.wait(ms(2200))?;
            }
        }
        let available = online();
        cancelled()?;
        ensure!(available, "Сеть недоступна · профиль сохранён");
        report(3, "Ошибка · начинаю подбор профиля", "");
        self.run_search("scan", search::Settings::load().width)
    }
    fn control(&mut self, mode: &str) -> Result<()> {
        let alt = self.alt.clone();
        if mode != "resume" {
            self.stop()?;
        }
        if mode != "pause" && active(&self.root)?.is_none() {
            self.start(&alt)?;
        }
        cancelled()?;
        self.save()?;
        report(
            100,
            if mode == "pause" {
                "zapret приостановлен"
            } else {
                "zapret запущен"
            },
            "",
        );
        Ok(())
    }
    fn scan(&mut self, mode: &str) -> Result<()> {
        self.scan_width(mode, search::Settings::load().width)
    }
    fn scan_width(&mut self, mode: &str, width: usize) -> Result<()> {
        ensure!(matches!(width, 1 | 2 | 4), "неверное число потоков");
        self.transaction(|p| p.run_search(mode, width))
    }
}
fn tray_background(mode: &str) -> bool {
    matches!(mode, "/monitor" | "/accept" | "/resume")
}
fn main() {
    if let Err(e) = run() {
        if *FIXED {
            report(-1, &format!("{e:#}"), "")
        } else if env::args().nth(1).is_some_and(|mode| tray_background(&mode)) {
            support::failure(&format!("{e:#}"));
            log(home().join("watch.log"), &format!("фоновая операция · {e:#}"));
        } else {
            alert(&format!("{e:#}"))
        }
        std::process::exit(1)
    }
}
fn run() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("");
    let arg = args.get(2).map(String::as_str).unwrap_or("");
    if mode == "/apply-update" {
        return apply_update(arg);
    }
    if mode == "/setup" || mode == "/fixed" {
        ensure!(
            unsafe { IsUserAnAdmin() } != 0,
            "Нужны права администратора"
        );
        env::set_var(
            "PATH",
            env::join_paths([
                sys(""),
                known(&FOLDERID_Windows),
                sys(r"WindowsPowerShell\v1.0"),
            ])?,
        );
        let gate = Handle(unsafe {
            CreateMutexW(
                null(),
                0,
                w(format!(r"Local\HappyZapretJob-{}", sid()?)).as_ptr(),
            )
        });
        ensure!(
            matches!(
                unsafe { WaitForSingleObject(gate.0, if mode == "/setup" { 240000 } else { 0 }) },
                0 | 128
            ),
            "Уже идёт проверка"
        );
        if mode == "/setup" {
            return install(arg);
        }
        ensure!(
            same(&env::current_exe()?, &exe()) && read(vault().join("ready")).trim() == sid()?,
            "Установка недоступна"
        );
        let mode = if arg == "scan" {
            read(home().join("mode.txt"))
        } else {
            String::new()
        };
        if !matches!(mode.as_str(), "watch" | "accept") {
            let _ = fs::remove_file(search::pending());
        }
        if mode == "clear_pool" {
            Pool::default().save()?;
            report(100, "пул очищен", "");
            return Ok(());
        }
        let mut p = Profile::load()?;
        p.detect()?;
        report(1, "Проверяю профиль…", "");
        return match arg {
            "check" => p.transaction(|p| p.check_profile(true)),
            "scan" => match mode.as_str() {
                "current" => p.current_only(),
                "watch" | "accept" => p.transaction(|p| p.watch(mode == "accept")),
                "pause" | "restart" | "resume" => p.transaction(|p| p.control(&mode)),
                _ => p.scan(&mode),
            },
            "update" => update(&mut p),
            "import" => import(&mut p, args.get(3).context("Укажите папку")?),
            _ => bail!("Неизвестная задача"),
        };
    }
    fs::create_dir_all(home())?;
    if mode == "/updated" {
        let stage = arg.to_owned();
        thread::spawn(move || clear_stage(&stage));
    }
    ui::run(mode)
}

mod draw;
#[link(name = "wininet")]
extern "system" {
    fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
}
fn network_available() -> bool {
    unsafe { InternetGetConnectedState(&mut 0, 0) != 0 }
}

fn shortlist(profiles: &[String], old: &str, table: &str) -> Vec<String> {
    let mut ranked = table
        .lines()
        .filter_map(|line| {
            let s = parse(line);
            let cost = score(&s);
            let name = line.split('|').next()?;
            let p = profiles.iter().find(|a| short(a) == name)?;
            (cost >= 0).then_some((s[0].len() < 10, cost, p))
        })
        .collect::<Vec<_>>();
    ranked.sort();
    let mut out = vec![old.to_owned()];
    for p in ranked.iter().map(|t| t.2).chain(profiles.iter()) {
        if !out.contains(p) {
            out.push(p.clone())
        }
        if out.len() == 3 {
            break;
        }
    }
    out
}
#[test]
fn quick_candidates() {
    let list = ["ALT", "ALT2", "ALT3", "ALT4"].map(|a| format!("general ({a})"));
    let q = shortlist(
        &list,
        &list[1],
        "ALT4|1|10|20|30\nALT|1|-1|20|20\nALT3|1|80|80|80",
    );
    assert_eq!(q, [list[1].clone(), list[3].clone(), list[2].clone()]);
}
