use super::*;
#[derive(Debug)]
pub(super) struct StartupFailure(pub String);
impl std::fmt::Display for StartupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for StartupFailure {}

use route::{Lane, Route, FIRST, PORTS};
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::System::JobObjects::*;

// Fail closed if Windows can allocate our source ports to ordinary sockets.
fn separate_dynamic_ports() -> bool {
    static SAFE: LazyLock<bool> = LazyLock::new(|| {
        let Ok(out) = hidden(sys("netsh.exe"))
            .args(["interface", "ipv4", "show", "dynamicport", "tcp"])
            .output()
        else {
            return false;
        };
        let values: Vec<u32> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| line.rsplit_once(':')?.1.trim().parse().ok())
            .collect();
        matches!(values.as_slice(),[start,count] if out.status.success() && *count>0 && (*start>=u32::from(FIRST+PORTS) || start.saturating_add(*count)<=u32::from(FIRST)))
    });
    *SAFE
}
fn filter(first: u16, count: u16) -> String {
    let last = first + count - 1;
    format!("ip and tcp and ((outbound and tcp.SrcPort >= {first} and tcp.SrcPort <= {last} and tcp.DstPort == 443) or (inbound and tcp.DstPort >= {first} and tcp.DstPort <= {last} and tcp.SrcPort == 443))")
}
fn main_filter() -> String {
    // WinDivert accepts "not ip" but rejects "not (expression)". Negate each
    // predicate, leaving IPv6, UDP and unrelated TCP connections untouched.
    let last = FIRST + PORTS - 1;
    format!(
        "(not ip or not tcp or \
         (outbound and (tcp.SrcPort < {FIRST} or tcp.SrcPort > {last} or tcp.DstPort != 443)) or \
         (inbound and (tcp.DstPort < {FIRST} or tcp.DstPort > {last} or tcp.SrcPort != 443)))"
    )
}
const PROGRAM: &str = r#""%BIN%winws2.exe""#;
fn compatible(s: &str) -> bool {
    s.matches(PROGRAM).count() == 1 && !s.contains("--wf-raw") && s.contains("--wf-tcp-out=")
}
// START /MIN still creates a console. START /B shares the BAT's windowless
// console and keeps the child in its startup job. Only change the launch
// flag, never a title, profile arguments, or other commands.
fn quiet_start(script: &str) -> Option<String> {
    let (before, _) = script.split_once(PROGRAM)?;
    let prefix = before.rsplit('\n').next()?.trim().trim_start_matches('@');
    let (start, rest) = prefix.split_once(char::is_whitespace).unwrap_or((prefix, ""));
    if !start.eq_ignore_ascii_case("start") {
        return None;
    }
    let mut flags = rest.trim();
    let has_title = flags.starts_with('"');
    if let Some(quoted) = flags.strip_prefix('"') {
        flags = quoted.split_once('"')?.1.trim();
    }
    let mut result = script.to_owned();
    match flags.to_ascii_lowercase().as_str() {
        "/b" => {}
        "/min" => {
            let end = before.trim_end().len();
            result.replace_range(end - flags.len()..end, "/b");
        }
        "" => result.insert_str(before.len(), "/b "),
        _ => return None,
    }
    if !has_title {
        // START treats the first quoted argument as a title, not a path.
        let pos = result.find(PROGRAM)?;
        result.insert_str(pos, "\"\" ");
    }
    Some(result)
}
pub(super) fn watchable(root: &Path, a: &str) -> bool {
    let s = read(root.join(format!("{a}.bat")));
    compatible(&s) && quiet_start(&s).is_some()
}
pub struct Launcher(pub String, pub Option<P>);
impl Drop for Launcher {
    fn drop(&mut self) {
        if let Some(p) = &self.1 {
            let _ = fs::remove_file(p);
        }
    }
}
pub fn launcher(root: &Path, a: &str) -> Result<Launcher> {
    prepare_launcher(root, a, false)
}
pub fn watch_launcher(root: &Path, a: &str) -> Result<Launcher> {
    prepare_launcher(root, a, true)
}
fn prepare_launcher(root: &Path, a: &str, watching: bool) -> Result<Launcher> {
    let s = read(root.join(format!("{a}.bat")));
    if !compatible(&s) || !separate_dynamic_ports() {
        ensure!(!watching, "профиль не поддерживает фоновую замену");
        return Ok(Launcher(a.into(), None));
    }
    let quiet = quiet_start(&s);
    ensure!(!watching || quiet.is_some(), "профиль требует ручного запуска");
    let name = format!("hz-{}", stamp());
    let file = root.join(format!("{name}.bat"));
    let cmd = quiet.unwrap_or(s).replace("%~n0", a).replace(
        PROGRAM,
        &format!("{PROGRAM} --wf-raw-filter=\"{}\"", main_filter()),
    );
    let mut out = fs::File::create_new(&file)?;
    let launcher = Launcher(name, Some(file));
    out.write_all(cmd.as_bytes())?;
    Ok(launcher)
}
// A PID can be reused. Pair it with the creation timestamp of the process.
pub fn identity(pid: u32) -> Result<String> {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        handle_identity(pid, h.0)
    }
}
pub(super) fn handle_identity(pid: u32, handle: HANDLE) -> Result<String> {
    unsafe {
        let mut times = [FILETIME::default(); 4];
        ensure!(
            GetProcessTimes(
                handle,
                &mut times[0],
                &mut times[1],
                &mut times[2],
                &mut times[3]
            ) != 0
        );
        Ok(format!(
            "{pid}-{}-{}",
            times[0].dwHighDateTime, times[0].dwLowDateTime
        ))
    }
}
pub fn managed(pid: u32) -> bool {
    identity(pid).is_ok_and(|id| read(vault().join("isolated.pid")) == id)
}
pub struct Options(String);
impl Options {
    pub fn load(root: &Path) -> Result<Self> {
        ensure!(
            separate_dynamic_ports(),
            "не удалось отделить тестовые порты от системных"
        );
        cancelled()?;
        let mut cmd=startup::Launch::spawn(hidden(sys("cmd.exe")).current_dir(root).args(["/d","/c"])
            .raw_arg("call service.bat load_game_filter >nul & call service.bat load_youtube_ws >nul & set GameFilter & set YoutubeWS")
            .stdout(std::process::Stdio::piped()))?;
        let mut stdout = cmd.child.stdout.take().unwrap();
        let reader = thread::spawn(move || {
            use std::io::Read;
            let mut data = Vec::new();
            stdout.by_ref().take(65536).read_to_end(&mut data)?;
            Ok::<_, std::io::Error>(data)
        });
        let result = cmd.wait(Some(&cancel::USER), ms(12500));
        drop(cmd);
        let data = reader
            .join()
            .map_err(|_| anyhow::anyhow!("ошибка чтения настроек"))??;
        result?;
        let text = String::from_utf8_lossy(&data).into_owned();

        ensure!(
            text.contains("GameFilterTCP=") && text.contains("GameFilterUDP="),
            "формат service.bat не поддерживается"
        );
        Ok(Self(text))
    }
    fn args(&self, s: &str, lane: Lane) -> Result<String> {
        ensure!(compatible(s), "формат профиля не поддерживает изоляцию");
        let mut args = s
            .split_once(PROGRAM)
            .unwrap()
            .1
            .replace("^\r\n", " ")
            .replace("^\n", " ")
            .replace("%BIN%", ".\\")
            .replace("%LUA%", "..\\lua\\")
            .replace("%LISTS%", "..\\lists\\");
        for key in [
            "GameFilterTCP",
            "GameFilterUDP",
            "YoutubeWSOptions",
            "YoutubeWSProfile",
        ] {
            let value = self
                .0
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{key}=")))
                .unwrap_or("");
            args = args.replace(&format!("%{key}%"), value);
        }
        let joined = args.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        let args = joined.trim();
        ensure!(
            !args.contains(['%', '\n', '\r', '^'])
                && !args.contains("--wf-raw")
                && args.starts_with("--wf-tcp-out="),
            "неподдерживаемые параметры профиля"
        );
        Ok(format!(
            "--wf-raw-filter=\"{}\" {args}",
            filter(lane.first, lane.count)
        ))
    }
    pub fn test(
        &self,
        root: &Path,
        name: &str,
        lane: Lane,
        n: usize,
        retry: u64,
    ) -> Result<Series> {
        self.test_with(root, name, lane, n, retry, &cancel::USER)
    }
    pub fn test_with(
        &self,
        root: &Path,
        name: &str,
        lane: Lane,
        n: usize,
        retry: u64,
        token: &cancel::Token,
    ) -> Result<Series> {
        token.check()?;
        let args = self.args(&read(root.join(format!("{name}.bat"))), lane)?;
        let dir = root.join("bin");
        // Stagger driver opens, but keep the measurement windows concurrent.
        let slot = lane.index();
        if slot >= 2 {
            token.wait(ms(65 * (slot - 1) as u64))?;
        }
        for attempt in 0..3 {
            token.check()?;
            match self.attempt(&dir, name, lane, (n, retry), &args, token) {
                Err(e) if attempt < 2 && e.is::<StartupFailure>() => {
                    if *FIXED {
                        log(vault().join("service.log"), &e.to_string());
                    }
                    #[cfg(test)]
                    super::scaling::failure(&e.to_string());
                    token.wait(ms(180 + slot as u64 * 90 + attempt * 360))?;
                }
                res => return res,
            }
        }
        unreachable!()
    }
    fn attempt(
        &self,
        dir: &Path,
        name: &str,
        lane: Lane,
        (n, retry): (usize, u64),
        args: &str,
        token: &cancel::Token,
    ) -> Result<Series> {
        // Never leave an isolated worker behind if Windows terminates the task.
        let job = unsafe {
            let job = Handle(CreateJobObjectW(null(), null()));
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            ensure!(
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as _,
                    std::mem::size_of_val(&info) as u32
                ) != 0
            );
            job
        };
        let mut child = hidden(dir.join("winws2.exe"))
            .current_dir(dir)
            .stderr(std::process::Stdio::piped())
            .raw_arg(args)
            .spawn()?;
        #[cfg(test)]
        let tracked = super::scaling::track(child.id());
        let errors = child.stderr.take().unwrap();
        let reader = thread::spawn(move || {
            use std::io::Read;
            let mut r = errors;
            let mut data = vec![];
            let _ = r.by_ref().take(4096).read_to_end(&mut data);
            let _ = std::io::copy(&mut r, &mut std::io::sink());
            String::from_utf8_lossy(&data)
                .trim()
                .replace(['\r', '\n'], " ")
        });
        let result = (|| {
            ensure!(
                unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } != 0,
                "не удалось ограничить процесс проверки"
            );
            token.wait(ms(350))?;
            if let Some(code) = child.try_wait()? {
                return Err(
                    StartupFailure(format!("{} не запустился ({code})", short(name))).into(),
                );
            }
            let route = Route::new(lane)?;
            let samples = routed_with(name, n, -1, 0, retry, Some(&route), token)?;
            ensure!(child.try_wait()?.is_none(), "профиль остановлен");
            Ok(samples)
        })();
        drop(job);
        let _ = child.kill();
        child.wait()?;
        #[cfg(test)]
        tracked.finish(child.as_raw_handle());
        let reason = reader.join().unwrap_or_default();
        if reason.is_empty() {
            result
        } else {
            result.context(reason)
        }
    }
}

#[test]
fn quiet_console_flag_is_scoped_to_the_profile_command() {
    for (old, new) in [
        ("start \"zapret: %~n0\" /min ", "start \"zapret: %~n0\" /b "),
        ("  @START \"/min\" /MIN  ", "  @START \"/min\" /b  "),
        ("start \"\" ", "start \"\" /b "),
        ("start /b ", "start /b \"\" "),
        ("start ", "start /b \"\" "),
    ] {
        let script = |prefix| format!("start /min other.exe\r\n{prefix}{PROGRAM} --wf-tcp-out=443 --file=/min\r\n");
        assert_eq!(quiet_start(&script(old)), Some(script(new)));
    }
    for prefix in ["echo start /min ", "start /wait ", "rem ", "start \"broken ", ""] {
        assert!(quiet_start(&format!("{prefix}{PROGRAM} --wf-tcp-out=443")).is_none());
    }
}

#[test]
fn separate_filters() {
    let main = main_filter();
    assert!(!main.contains("not ("));
    for (local, remote) in [("SrcPort", "DstPort"), ("DstPort", "SrcPort")] {
        assert!(main.contains(&format!(
            "tcp.{local} < {FIRST} or tcp.{local} > {} or tcp.{remote} != 443",
            FIRST + PORTS - 1
        )));
    }
    let opts = Options("GameFilterTCP=12\nGameFilterUDP=12".into());
    let s = format!("start {PROGRAM} --wf-tcp-out=443,%GameFilterTCP% ^\r\n --filter-tcp=443");
    for (slot, range) in [
        (0, "41000 and tcp.SrcPort <= 41999"),
        (1, "42000 and tcp.SrcPort <= 42999"),
    ] {
        assert!(opts
            .args(&s, Lane::new(slot, 2).unwrap())
            .unwrap()
            .contains(range));
    }
    assert!(opts
        .args(&(s + " --wf-raw=bad"), Lane::new(0, 1).unwrap())
        .is_err());
}
// Uses only the installed filter parser. No driver handles, processes or
// packets are opened, so this also works with the user's active profile.
#[test]
#[ignore = "requires an installed WinDivert.dll"]
fn installed_filter_parser() -> Result<()> {
    use std::ffi::CString;
    use windows_sys::Win32::System::LibraryLoader::*;
    let dll = Profile::load()?.root.join(r"bin\WinDivert.dll");
    safe(&dll)?;
    struct Library(HMODULE);
    impl Drop for Library {
        fn drop(&mut self) {
            unsafe { FreeLibrary(self.0) };
        }
    }
    let module =
        unsafe { LoadLibraryExW(w(&dll).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    ensure!(!module.is_null(), "{}", std::io::Error::last_os_error());
    let library = Library(module);
    type Compile =
        unsafe extern "C" fn(*const i8, i32, *mut i8, u32, *mut *const i8, *mut u32) -> i32;
    let symbol =
        unsafe { GetProcAddress(library.0, c"WinDivertHelperCompileFilter".as_ptr().cast()) }
            .context("WinDivertHelperCompileFilter missing")?;
    let compile: Compile = unsafe { std::mem::transmute(symbol) };
    let validate = |s: String| -> Result<()> {
        let expr = CString::new(s)?;
        let mut pos = 0;
        let ok = unsafe { compile(expr.as_ptr(), 0, null_mut(), 0, null_mut(), &mut pos) };
        ensure!(ok != 0, "WinDivert syntax error at {pos}: {expr:?}");
        Ok(())
    };
    validate(format!("(ip or ipv6) and {}", main_filter()))?;
    for width in 1..=route::MAX {
        for i in 0..width {
            let lane = Lane::new(i, width)?;
            validate(filter(lane.first, lane.count))?;
        }
    }
    Ok(())
}
#[test]
#[ignore]
fn installed_profiles() -> Result<()> {
    let p = Profile::load()?;
    let opt = Options::load(&p.root)?;
    let list = profiles(&p.root);
    ensure!(!list.is_empty());
    for a in &list {
        ensure!(watchable(&p.root, a), "no background launcher for {a}");
        opt.args(&read(p.root.join(format!("{a}.bat"))), Lane::new(0, 1)?)
            .context(a.clone())?;
    }
    println!("validated {} profiles", list.len());
    Ok(())
}
