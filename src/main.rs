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
mod job_gate;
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
#[cfg(feature = "terminal")]
mod hosts_review;
#[cfg(feature = "terminal")]
mod service_lists;
#[cfg(feature = "terminal")]
mod service_ui_ops;
mod ui;
const NAME: &str = "happy zapret";
const VERSION: &str = env!("CARGO_PKG_VERSION");
// Unit tests opt into their own isolated fixtures independently of the binary.
const MOTION_PREVIEW: bool = cfg!(all(feature = "motion-preview", not(test)));
fn w(t: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    t.as_ref().encode_wide().chain([0]).collect()
}
fn string(a: &[u16]) -> String {
    String::from_utf16_lossy(a.split(|i| *i == 0).next().unwrap_or_default())
}
fn known(id: &windows_sys::core::GUID) -> Result<P> {
    use std::os::windows::ffi::OsStringExt;
    // SAFETY: the shell owns the UTF-16 buffer until we copy it. Its return
    // value is initialized to null and must be freed even on a failed lookup.
    unsafe {
        let mut p = null_mut();
        let hr = SHGetKnownFolderPath(id, 0, null_mut(), &mut p);
        if hr < 0 || p.is_null() {
            CoTaskMemFree(p.cast());
            bail!("Windows не вернула путь к папке (0x{hr:08X})");
        }
        let s = std::ffi::OsString::from_wide(windows_core::PCWSTR::from_raw(p).as_wide());
        CoTaskMemFree(p.cast());
        let path = P::from(s);
        ensure!(path.is_absolute(), "Windows вернула неполный путь к папке");
        Ok(path)
    }
}
struct SystemPaths {
    vault: P,
    home: P,
    system: P,
}
static PATHS: LazyLock<Result<SystemPaths>> = LazyLock::new(|| {
    Ok(SystemPaths {
        vault: known(&FOLDERID_ProgramFiles)
            .context("Недоступна папка Program Files")?
            .join(NAME),
        home: known(&FOLDERID_LocalAppData)
            .context("Недоступна папка LocalAppData")?
            .join("Zapret Watch"),
        system: known(&FOLDERID_System).context("Недоступна системная папка Windows")?,
    })
});
fn paths() -> &'static SystemPaths {
    // main checks this immutable result before starting any work or logging.
    PATHS.as_ref().unwrap_or_else(|_| std::process::exit(1))
}
#[test]
fn missing_windows_folder_does_not_fall_back_to_the_working_directory() {
    assert!(known(&windows_sys::core::GUID::from_u128(0)).is_err());
    assert!(
        paths().home.is_absolute() && paths().vault.is_absolute() && paths().system.is_absolute()
    );
}
#[cfg(any(test, feature = "motion-preview"))]
static LAB_STATE: std::sync::OnceLock<P> = std::sync::OnceLock::new();
fn vault() -> P {
    #[cfg(any(test, feature = "motion-preview"))]
    if let Some(dir) = LAB_STATE.get() {
        return dir.clone();
    }
    if MOTION_PREVIEW {
        std::process::exit(1);
    }
    paths().vault.clone()
}
fn exe() -> P {
    vault().join("happy zapret.exe")
}
fn home() -> P {
    #[cfg(any(test, feature = "motion-preview"))]
    if let Some(dir) = LAB_STATE.get() {
        return dir.clone();
    }
    if MOTION_PREVIEW {
        std::process::exit(1);
    }
    paths().home.clone()
}
fn sys(s: &str) -> P {
    paths().system.join(s)
}
fn hidden(path: impl AsRef<Path>) -> Command {
    let mut c = Command::new(path.as_ref());
    c.creation_flags(0x08000000);
    c
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn clock() -> String {
    let mut t = SYSTEMTIME::default();
    // SAFETY: t is writable and the function returns before the borrow ends.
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
// Acquire cleanup ownership only after create_new succeeds. Never unlink
// another writer's file on a name collision, including failed installations.
pub(crate) struct TemporaryFile(P);
impl TemporaryFile {
    fn create(path: P, write: impl FnOnce(&mut fs::File) -> std::io::Result<()>) -> Result<Self> {
        let mut file = fs::File::create_new(&path)?;
        let temp = Self(path);
        let result = write(&mut file);
        drop(file);
        result?;
        Ok(temp)
    }
    fn staged(path: &Path, data: impl AsRef<[u8]>) -> Result<Self> {
        let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), stamp()));
        Self::create(tmp, |f| f.write_all(data.as_ref()))
    }
    fn publish(mut self, dest: &Path) -> Result<()> {
        self.try_publish(dest)
    }
    fn try_publish(&mut self, dest: &Path) -> Result<()> {
        // A reader can transiently block replacement on Windows.
        for delay in [10, 20, 40, 80, 160, 320, 640, 0] {
            match fs::rename(&self.0, dest) {
                Ok(()) => {
                    self.0.clear();
                    return Ok(());
                }
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && delay != 0 => {
                    thread::sleep(ms(delay))
                }
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!()
    }
}
impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            for delay in [10, 30, 80] {
                match fs::remove_file(&self.0) {
                    Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                        thread::sleep(ms(delay));
                    }
                    _ => return,
                }
            }
            let _ = fs::remove_file(&self.0);
        }
    }
}
fn atomic(p: P, s: impl AsRef<[u8]>) -> Result<()> {
    TemporaryFile::staged(&p, s)?.publish(&p)
}
fn log(p: P, s: &str) {
    // Keep one previous log. Rotation is best effort if a reader holds it
    // open. Never truncate a file in place or follow a reparse point.
    let _ = append_log(&p, s, 4 * 1024 * 1024);
}
fn append_log(p: &Path, s: &str, limit: u64) -> std::io::Result<()> {
    let entry = format!("{}  {s}\n", clock());
    if let Ok(meta) = fs::symlink_metadata(p) {
        if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        if meta.len().saturating_add(entry.len() as u64) > limit {
            let previous = p.with_extension("log.previous");
            let _ = fs::rename(p, previous);
        }
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)?
        .write_all(entry.as_bytes())
}
#[test]
fn log_rotation_keeps_the_last_complete_file() -> Result<()> {
    let dir = env::temp_dir().join(format!("hz-log-{}", stamp()));
    fs::create_dir(&dir)?;
    let file = dir.join("watch.log");
    for msg in ["first", "second", "третий"] {
        append_log(&file, msg, 32)?;
    }
    assert!(read(&file).ends_with("третий\n"));
    assert!(read(dir.join("watch.log.previous")).ends_with("second\n"));
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    fs::remove_dir_all(dir)?;
    Ok(())
}
fn caption(s: &str) -> String {
    // Keep literal profile names (including compound names), paths and URLs intact.
    if s.contains('\\') || s.contains("://") {
        return s.to_owned();
    }
    let mut result = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(first) = rest.chars().next() {
        let mut len = 0;
        if rest.starts_with(['A', 'E', 'F', 'S', 'G']) {
            for (i, c) in rest.char_indices() {
                if !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ') {
                    break;
                }
                let end = i.saturating_add(c.len_utf8());
                let (word, suffix) = rest.split_at(end);
                if profile_id(word) && !suffix.starts_with(char::is_alphanumeric) {
                    len = end;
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
            result.extend(first.to_lowercase());
            rest = &rest[first.len_utf8()..];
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
    // SAFETY: both UTF-16 strings remain terminated and live for this modal call.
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
    // SAFETY: the dialog uses no owner and does not retain these UTF-16 pointers.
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
        // SAFETY: Handle owns one closeable kernel handle or a failure sentinel.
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
    // SAFETY: Toolhelp receives a sized, fully initialized record. All handles
    // live through the synchronous calls, and len is the UTF-16 buffer capacity.
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if snap.0 == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error()).context("нет снимка процессов");
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = u32::try_from(size_of::<PROCESSENTRY32W>())?;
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
                let mut len = u32::try_from(b.len())?;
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
                let path = b
                    .get(..len as usize)
                    .context("Слишком длинный путь процесса")?;
                list.push((e.th32ProcessID, P::from(string(path))));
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
    // SAFETY: path lookup, identity check, termination and wait all use the
    // same owned process handle. The query gets the exact UTF-16 capacity.
    unsafe {
        let h = Handle(OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | 0x100000,
            0,
            pid,
        ));
        if h.0.is_null() {
            return Err(std::io::Error::last_os_error()).context("Не удалось открыть процесс");
        }
        let mut b = [0; 4096];
        let mut n = u32::try_from(b.len())?;
        ensure!(
            QueryFullProcessImageNameW(h.0, 0, b.as_mut_ptr(), &mut n) != 0
                && b.get(..n as usize)
                    .is_some_and(|s| same(&P::from(string(s)), path)),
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
        // SAFETY: EnumWindows forwards the pointer to our live pair synchronously.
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
    // SAFETY: the callback borrows pair only while EnumWindows runs and
    // neither stores nor frees the pointer.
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

static FIXED: LazyLock<bool> =
    LazyLock::new(|| !MOTION_PREVIEW && env::args().nth(1).as_deref() == Some("/fixed"));
static STATUS: Mutex<String> = Mutex::new(String::new());
// These channels hold replaceable UI snapshots only. Drop a stale snapshot
// after an interrupted writer. Never use this for stateful transaction locks.
fn mailbox<T: Default>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(|e| {
        let mut state = e.into_inner();
        *state = T::default();
        slot.clear_poison();
        state
    })
}
#[test]
fn broken_ui_channel_accepts_the_next_complete_message() {
    let slot = Mutex::new(String::from("partial"));
    let _ = std::panic::catch_unwind(|| {
        let _held = slot.lock().unwrap();
        panic!("channel test")
    });
    assert!(mailbox(&slot).is_empty());
    *mailbox(&slot) = "ready".into();
    assert_eq!(*mailbox(&slot), "ready");
}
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
        *mailbox(&STATUS) = out;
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
                    .all(|c| c != std::path::Component::ParentDir),
            "Проверьте папку zapret"
        );
        ensure!(
            validated_profiles(&root)?.contains(&alt),
            "Выбранный профиль отсутствует"
        );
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
        if launch.1.is_none() {
            let _ = atomic(vault().join("started.pid"), &identity);
        }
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
        search::review_offer(&id, &s);
        self.complete(&s, grade(&s))
    }
    fn login(&mut self) -> Result<()> {
        let a = self.alt.clone();
        let launch = Instant::now();
        let mut expected = None;
        // Commit a successful start before checking the network. A later
        // failed scan must restore that profile, not the pre-login idle state.
        let start = self.transaction(|p| {
            if active(&p.root)?.is_none() {
                report(3, "Запускаю сохранённый профиль", "");
                p.start(&a)?;
            }
            let pid = active(&p.root)?.context("профиль остановлен при запуске")?;
            let id = isolate::identity(pid)?;
            p.guard
                .as_ref()
                .context("нет состояния запуска")?
                .check(Some(&id))?;
            expected = Some(id);
            Ok(())
        });
        match start {
            Ok(()) => log(
                vault().join("service.log"),
                &format!(
                    "автозапуск · процесс профиля подтверждён за {} мс",
                    launch.elapsed().as_millis()
                ),
            ),
            Err(e) if e.is::<isolate::StartupFailure>() && active(&self.root)?.is_none() => {
                log(vault().join("service.log"), &format!("автозапуск · {e:#}"));
            }
            Err(e) => return Err(e),
        };
        cancelled()?;
        login::await_link(
            network_available,
            |d| cancel::USER.wait(d),
            || report(3, "Ожидаю сеть для проверки", ""),
        )?;
        self.transaction(|p| {
            let current = p.guard.as_ref().and_then(|g| g.expected.as_ref());
            if current.is_none() {
                let available = online();
                cancelled()?;
                ensure!(available, "Сеть недоступна · профиль сохранён");
                report(3, "Профиль не запустился · начинаю подбор", "");
                return p.recover_startup(search::Settings::load().width);
            }
            ensure!(current == expected.as_ref(), "профиль изменён извне");
            p.check()
        })
    }
    fn check(&mut self) -> Result<()> {
        let pid = active(&self.root)?.context("профиль остановлен")?;
        let identity = isolate::identity(pid)?;
        let result = login::verify(
            |base| {
                let s = measure(&self.alt, 5, base, 42)?;
                cancelled()?;
                ensure!(
                    active(&self.root)? == Some(pid) && isolate::identity(pid)? == identity,
                    "профиль изменился во время проверки"
                );
                Ok(s)
            },
            || {
                report(48, "Ошибка подключения · повторяю проверку", "");
                cancel::USER.wait(ms(2200))
            },
            || {
                let available = online();
                cancelled()?;
                Ok(available)
            },
        )?;
        if let Some(s) = result {
            return self.complete(&s, "Все тесты пройдены");
        }
        report(3, "Сбой повторился · начинаю подбор профиля", "");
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
    // The preview must not parse /setup, /fixed, /apply-update or tray commands.
    #[cfg(feature = "motion-preview")]
    if MOTION_PREVIEW {
        if let Err(error) = ui::run_preview() {
            alert(&format!("ASCII test · {error:#}"));
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = PATHS.as_ref() {
        if !*FIXED
            && !env::args()
                .nth(1)
                .is_some_and(|mode| tray_background(&mode))
        {
            alert(&format!("{e:#}"));
        }
        std::process::exit(1);
    }
    if let Err(e) = run() {
        if *FIXED {
            // Errors before acquiring the job lock cannot own result.txt.
            log(
                vault().join("service.log"),
                &format!("фоновая задача · {e:#}"),
            );
        } else if env::args()
            .nth(1)
            .is_some_and(|mode| tray_background(&mode))
        {
            support::failure(&format!("{e:#}"));
            log(
                home().join("watch.log"),
                &format!("фоновая операция · {e:#}"),
            );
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
        // SAFETY: IsUserAnAdmin reads the calling token and takes no pointers.
        let elevated = unsafe { IsUserAnAdmin() } != 0;
        ensure!(elevated, "Нужны права администратора");
        env::set_var(
            "PATH",
            env::join_paths([
                sys(""),
                known(&FOLDERID_Windows)?,
                sys(r"WindowsPowerShell\v1.0"),
            ])?,
        );
        let id = sid()?;
        let wait = if mode == "/setup" { 240000 } else { 0 };
        return job_gate::exclusive(&job_gate::name(&id), wait, || {
            if mode == "/setup" {
                return install(arg);
            }
            ensure!(
                same(&env::current_exe()?, &exe()) && read(vault().join("ready")).trim() == id,
                "Установка недоступна"
            );
            #[cfg(feature = "terminal")]
            if arg == "service-ui" {
                return service_ui_ops::execute(args.get(3..).context("Нет параметров задачи")?);
            }
            let result = cancel::worker(|| run_fixed(arg, &args));
            if let Err(e) = &result {
                report(-1, &format!("{e:#}"), "");
            }
            result
        });
    }
    fs::create_dir_all(home())?;
    if mode == "/updated" {
        let stage = arg.to_owned();
        thread::spawn(move || clear_stage(&stage));
    }
    ui::run(mode)
}

fn run_fixed(arg: &str, args: &[String]) -> Result<()> {
    let mode = if arg == "scan" {
        read(home().join("mode.txt"))
    } else {
        String::new()
    };
    let (mode, expected) = search::worker_mode(&mode)?;
    if !matches!(mode, "watch" | "accept" | "current" | "clear_pool") {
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
    match arg {
        "check" => p.login(),
        "scan" => match mode {
            "current" => p.current_only(),
            "watch" | "accept" => p.transaction(|p| p.watch_request(expected)),
            "pause" | "restart" | "resume" => p.transaction(|p| p.control(mode)),
            _ => p.scan(mode),
        },
        "update" => update(&mut p, args.get(3).zip(args.get(4))),
        "import" => import(&mut p, args.get(3).context("Укажите папку")?),
        _ => bail!("Неизвестная задача"),
    }
}

mod draw;
#[link(name = "wininet")]
extern "system" {
    fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
}
fn network_available() -> bool {
    // SAFETY: the result flags point to a writable DWORD, reserved must be zero.
    unsafe { InternetGetConnectedState(&mut 0, 0) != 0 }
}

fn shortlist(profiles: &[String], old: &str, table: &str) -> Vec<String> {
    let mut ranked = table
        .lines()
        .filter_map(|line| {
            let s = parse(line);
            let stats = ProfileStats::new(&s);
            let name = line.split('|').next()?;
            let p = profiles.iter().find(|a| short(a) == name)?;
            stats.qualified(s[0].len()).then_some((
                stats.unhealthy(),
                s[0].len() < 10,
                stats.score,
                p,
            ))
        })
        .collect::<Vec<_>>();
    ranked.sort();
    let mut out = vec![old.to_owned()];
    for p in ranked.iter().map(|t| t.3).chain(profiles.iter()) {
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
        "ALT4|1|10|20|30|80|80|80\nALT|1|-1|20|20\nALT3|1|80|80|80|80|80|80",
    );
    assert_eq!(q, [list[1].clone(), list[3].clone(), list[2].clone()]);
}
