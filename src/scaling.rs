use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::System::ProcessStatus::*;
pub fn failure(message: &str) {
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("starts.log")
    {
        let _ = writeln!(f, "{} {message}", clock());
    }
}
static CHILDREN: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static CPU: AtomicU64 = AtomicU64::new(0);
pub struct Tracked(u32);
pub fn track(pid: u32) -> Tracked {
    CHILDREN.lock().unwrap().push(pid);
    Tracked(pid)
}
fn cpu(h: HANDLE) -> u64 {
    unsafe {
        let mut t = [FILETIME::default(); 4];
        assert_ne!(
            GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3]),
            0
        );
        t[2..]
            .iter()
            .map(|x| (x.dwHighDateTime as u64) << 32 | x.dwLowDateTime as u64)
            .sum()
    }
}
impl Tracked {
    pub fn finish(self, h: HANDLE) {
        CPU.fetch_add(cpu(h), Relaxed);
    }
}
impl Drop for Tracked {
    fn drop(&mut self) {
        CHILDREN.lock().unwrap().retain(|v| *v != self.0)
    }
}
fn mem(h: HANDLE) -> [usize; 2] {
    unsafe {
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        if K32GetProcessMemoryInfo(
            h,
            (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            std::mem::size_of_val(&m) as u32,
        ) == 0
        {
            return [0, 0];
        }
        [m.WorkingSetSize, m.PrivateUsage]
    }
}
pub(crate) fn measure_stage<T>(
    file: &mut fs::File,
    width: usize,
    phase: &str,
    job: impl FnOnce(&mut fs::File) -> Result<T>,
) -> Result<T> {
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        let sampler = scope.spawn(|| {
            let mut peaks = [0; 5];
            while !done.load(Relaxed) {
                let mut child = [0usize; 2];
                let mut live = 0;
                unsafe {
                    for id in CHILDREN.lock().unwrap().iter() {
                        let proc = Handle(OpenProcess(
                            PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                            0,
                            *id,
                        ));
                        let m = mem(proc.0);
                        if m[0] > 0 {
                            live += 1
                        }
                        child[0] += m[0];
                        child[1] += m[1];
                    }
                    let own = mem(GetCurrentProcess());
                    for (i, n) in [
                        child[0] + own[0],
                        child[1] + own[1],
                        child[0],
                        child[1],
                        live,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        peaks[i] = peaks[i].max(n);
                    }
                }
                thread::sleep(ms(50));
            }
            peaks
        });
        let parent = unsafe { GetCurrentProcess() };
        let c = cpu(parent);
        CPU.store(0, Relaxed);
        let t = Instant::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(file)));
        let wall = t.elapsed().as_millis();
        done.store(true, Relaxed);
        let parent_ms = (cpu(parent) - c) as f64 / 10000.;
        let child_ms = CPU.load(Relaxed) as f64 / 10000.;
        let [ws, private, workers, privw, live] = sampler.join().unwrap();
        writeln!(file,"stats;{width};{phase};{wall};{parent_ms};{child_ms};{ws};{private};{workers};{privw};{live}")?;
        result.unwrap()
    })
}
#[test]
fn widths() {
    let mut cfg = search::Settings {
        width: 1,
        enabled: false,
        auto: false,
    };
    for width in [1, 2, 4, 1] {
        assert_eq!(cfg.width, width);
        cfg.cycle();
        let mut last = route::FIRST;
        for i in 0..width {
            let lane = route::Lane::new(i, width).unwrap();
            assert_eq!(lane.first, last);
            last += lane.count;
        }
        assert_eq!(last, route::FIRST + route::PORTS);
        assert!(route::Lane::new(width, width).is_err());
    }
    assert!(route::Lane::new(0, 8).is_err());
}
#[test]
#[ignore]
fn compare_widths() -> Result<()> {
    ensure!(unsafe { IsUserAnAdmin() } != 0);
    let mut out = fs::File::create_new("scaling.log")?;
    let result = (|| -> Result<()> {
        let p = Profile::load()?;
        ensure!(active(&p.root)?.is_none(), "active profile");
        let opt = isolate::Options::load(&p.root)?;
        let names = profiles(&p.root);
        ensure!(names.len() >= 8);
        let all = Instant::now();
        let mut good = vec![];
        let mut bad = vec![];
        let batch = |f: &mut fs::File,
                     width: usize,
                     phase: &str,
                     id: usize,
                     list: &[String]|
         -> Result<Vec<Series>> {
            ensure!(active(&p.root)?.is_none(), "main profile changed");
            let t = Instant::now();
            let tests = p.batch(&opt, list)?;
            for (slot, (a, s)) in list.iter().zip(&tests).enumerate() {
                writeln!(
                    f,
                    "row;{width};{phase};{id};{slot};{};{};{};{}",
                    short(a),
                    t.elapsed().as_millis(),
                    score(s),
                    row(a, s)
                )?;
            }
            f.flush()?;
            Ok(tests)
        };
        // A resumed run can reuse the original isolated baseline for control groups.
        let reference = read("baseline.log");
        for line in reference.lines() {
            let fields: Vec<_> = line.split(';').collect();
            if fields.len() != 9 || fields[..3] != ["row", "1", "scan"] {
                continue;
            }
            let a = names
                .iter()
                .find(|a| short(a) == fields[5])
                .context("профиль изменён")?;
            if fields[7].parse::<i32>()? < 0 {
                bad.push(a.clone());
            } else {
                good.push(a.clone());
            }
        }
        if !reference.is_empty() {
            ensure!(good.len() + bad.len() == names.len());
        }
        for width in [1, 2, 4] {
            if !reference.is_empty() && width < 4 {
                continue;
            }
            let mut ranked = vec![];
            measure_stage(&mut out, width, "scan", |f| {
                for (idx, list) in names.chunks(width).enumerate() {
                    let tests = batch(f, width, "scan", idx, list)?;
                    for (a, s) in list.iter().zip(tests) {
                        let stats = ProfileStats::new(&s);
                        if stats.score >= 0 {
                            ranked.push((stats.score, a));
                        } else if width == 1 {
                            bad.push(a.clone());
                        }
                    }
                }
                Ok(())
            })?;
            ranked.sort_by_key(|r| r.0);
            if width == 1 {
                good = ranked.iter().map(|r| r.1.clone()).collect();
            }
            measure_stage(&mut out, width, "final", |f| {
                let mut count = 0;
                for (id, (_, a)) in ranked.iter().enumerate() {
                    ensure!(active(&p.root)?.is_none());
                    let t = Instant::now();
                    let s = opt.test(&p.root, a, route::Lane::new(0, 1)?, 10)?;
                    let cost = score(&s);
                    writeln!(
                        f,
                        "row;{width};final;{id};0;{};{};{};{}",
                        short(a),
                        t.elapsed().as_millis(),
                        cost,
                        row(a, &s)
                    )?;
                    if cost >= 0 {
                        count += 1;
                    }
                    if count == 3 {
                        break;
                    }
                }
                Ok(())
            })?;
        }
        if !good.is_empty() && !bad.is_empty() {
            for width in [2, 4] {
                for phase in ["good", "mixed", "reverse", "bad", "same-good", "same-bad"] {
                    let list = (0..width)
                        .map(|i| {
                            let g = &good[i % good.len()];
                            let b = &bad[i % bad.len()];
                            match phase {
                                "good" => g,
                                "bad" => b,
                                "mixed" if i % 2 == 0 => g,
                                "reverse" if i % 2 == 1 => g,
                                "same-good" => &good[0],
                                "same-bad" => &bad[0],
                                _ => b,
                            }
                            .clone()
                        })
                        .collect::<Vec<_>>();
                    batch(&mut out, width, phase, 0, &list)?;
                }
            }
            for a in good.iter().take(2).chain(bad.iter().take(2)) {
                batch(&mut out, 1, "repeat", 0, std::slice::from_ref(a))?;
            }
        }
        ensure!(active(&p.root)?.is_none());
        writeln!(out, "elapsed;{}", all.elapsed().as_millis())?;
        Ok(())
    })();
    writeln!(out, "end {result:?}")?;
    result
}

// Hardware-only regression lab. Never run via the normal test suite.
// The working directory must be fresh. No writes to the installed history.
#[test]
#[ignore = "requires UAC, explicitly prepared lab directory and an interruption of the active connection"]
fn recovery_lab() -> Result<()> {
    ensure!(unsafe { IsUserAnAdmin() } != 0, "admin required");
    let dir = env::current_dir()?;
    let input = read(dir.join("requested-profile.txt"));
    ensure!(!input.trim().is_empty(), "missing explicit profile");
    let mut out = fs::File::create_new(dir.join("recovery.log"))?;
    let start = Instant::now();
    let result = (|| -> Result<()> {
        let gate = Handle(unsafe {
            CreateMutexW(
                null(),
                0,
                w(format!(r"Local\HappyZapretJob-{}", sid()?)).as_ptr(),
            )
        });
        ensure!(
            matches!(unsafe { WaitForSingleObject(gate.0, 0) }, 0 | 128),
            "already busy"
        );
        let mut p = Profile::load()?;
        p.detect()?;
        let original = p.alt.clone();
        let initial_pid = active(&p.root)?.context("no primary profile")?;
        ensure!(short(&original) == input.trim(), "wrong active profile");
        let profiles = profiles(&p.root);
        let mut planned = profiles.clone();
        Pool::load(&profiles).select(&mut planned, "scan");
        let baseline = fs::read(vault().join("pool.json"))?;
        let installed = vault();
        let initial_id = isolate::identity(initial_pid)?;
        let managed_before = isolate::managed(initial_pid);
        let initial_title = title(initial_pid);
        writeln!(
            out,
            "before;{};{};{};{initial_title}",
            short(&original),
            initial_pid,
            planned.len()
        )?;
        // Never allow a different process to take this profile's place.
        ensure!(initial_title.is_empty() || initial_title.ends_with(&original));
        p.owned = initial_pid;
        let temp = dir.join("state");
        fs::create_dir(&temp)?;
        if managed_before {
            atomic(temp.join("isolated.pid"), &initial_id)?;
        }
        LAB_STATE.set(temp.clone()).unwrap();
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            let mut ok = 0;
            if !managed_before {
                p.stop()?;
                p.start(&original)?;
            }
            let pid = active(&p.root)?.context("primary did not survive")?;
            writeln!(
                out,
                "managed;{pid};{};budget={PROBE_MS}",
                isolate::managed(pid)
            )?;
            ensure!(isolate::managed(pid), "main filter did not start");
            let alt = profiles
                .iter()
                .find(|a| short(a) == "ALT7" && *a != &original)
                .or_else(|| profiles.iter().find(|a| *a != &original))
                .context("missing alternate")?;
            // Exercise the underlying manual hotkey handler with a lab-only offer.
            // Neither user settings nor the installed replacement file is touched.
            search::Settings {
                width: 2,
                enabled: true,
                auto: false,
            }
            .save()?;
            atomic(
                search::pending(),
                format!("{}\n{alt}", isolate::identity(pid)?),
            )?;
            let now = Instant::now();
            let accepted = p.transaction(|p| p.watch(true));
            writeln!(
                out,
                "hotkey;{};{};{accepted:?}",
                now.elapsed().as_millis(),
                short(&p.alt)
            )?;
            ensure!(
                active(&p.root)?.is_some_and(isolate::managed),
                "hotkey lost primary"
            );
            if p.alt != original {
                p.stop()?;
                p.start(&original)?;
            }
            let _ = fs::remove_file(search::pending());
            let now = Instant::now();
            let watch = p.transaction(|p| p.watch(false));
            writeln!(
                out,
                "watch;{};{};{watch:?}",
                now.elapsed().as_millis(),
                short(&p.alt)
            )?;
            ensure!(active(&p.root)?.is_some_and(isolate::managed) && p.alt == original);
            // Real launch cancellation: the lab marker is raised only when a new
            // worker PID is visible, before the launch guard commits the child.
            let before = active(&p.root)?.context("primary missing")?;
            let now = Instant::now();
            let (aborted, seen) = thread::scope(|scope| -> Result<_> {
                let root = p.root.clone();
                let cancel_file = temp.join("cancel");
                let watcher = scope.spawn(move || -> Result<_> {
                    while now.elapsed() < ms(9000) {
                        if let Ok(Some(pid)) = active(&root) {
                            if pid != before {
                                atomic(cancel_file, "1")?;
                                return Ok(Some(pid));
                            }
                        }
                        thread::sleep(ms(10));
                    }
                    Ok(None)
                });
                let aborted = p.transaction(|p| {
                    p.stop()?;
                    p.start(alt)?;
                    cancel::USER.wait(ms(1000))
                });
                let seen = watcher.join().unwrap()?;
                Ok((aborted, seen))
            })?;
            cancel::begin()?;
            let restored = active(&p.root)?.context("no primary after cancellation")?;
            writeln!(
                out,
                "cancel;{};before={before};during={seen:?};restored={restored};{};{aborted:?}",
                now.elapsed().as_millis(),
                short(&p.alt)
            )?;
            ensure!(
                aborted.is_err()
                    && seen.is_some()
                    && seen != Some(restored)
                    && p.alt == original
                    && isolate::managed(restored),
                "cancellation check"
            );
            let post = measure(&original, 3, -1, 0)?;
            writeln!(out, "after_cancel;{}", row(&original, &post))?;
            for width in [2, 4, 1] {
                let mode = if width == 2 { "connected" } else { "scan" };
                atomic(temp.join("pool.json"), &baseline)?;
                let progress = temp.join("comparison.txt");
                if progress.exists() {
                    fs::remove_file(&progress)?;
                }
                let t = Instant::now();
                writeln!(out, "start;{width};{mode};{}", short(&p.alt))?;
                let outcome = measure_stage(&mut out, width, mode, |_| p.scan_width(mode, width));
                let elapsed = t.elapsed().as_millis();
                let text = read(&progress);
                let count = text.lines().filter(|l| !parse(l)[0].is_empty()).count();
                let good = text
                    .lines()
                    .filter(|l| ProfileStats::new(&parse(l)).critical_ok())
                    .count();
                writeln!(
                    out,
                    "result;{width};{elapsed};{count};{good};{};{outcome:?}",
                    short(&p.alt)
                )?;
                if !text.is_empty() {
                    fs::write(dir.join(format!("rows-{width}.txt")), &text)?;
                }
                let pid = active(&p.root)?.context("no active profile after search")?;
                let managed = isolate::managed(pid);
                let names_match = text
                    .lines()
                    .map(|line| line.split('|').next().unwrap_or(""))
                    .eq(planned.iter().map(|a| short(a)));
                writeln!(
                    out,
                    "verified;{width};managed={managed};same_list={names_match};pid={pid}"
                )?;
                if outcome.is_ok() && count == planned.len() && managed && names_match {
                    ok += 1;
                }
            }
            ensure!(ok == 3, "only {ok}/3 complete");
            Ok(())
        }));
        let restore = (|| -> Result<()> {
            p.guard = None;
            let _ = cancel::begin();
            if let Some(pid) = active(&p.root)? {
                ensure!(pid == p.owned, "external process changed");
                if p.alt != original || isolate::managed(pid) != managed_before {
                    p.stop()?;
                }
            }
            if active(&p.root)?.is_none() {
                p.launch_profile(&original, managed_before)?;
            }
            thread::sleep(ms(600));
            ensure!(active(&p.root)? == Some(p.owned));
            let id = isolate::identity(p.owned)?;
            if managed_before {
                ensure!(isolate::managed(p.owned), "primary filter missing");
                if id != initial_id {
                    atomic(installed.join("isolated.pid"), &id)?;
                }
            }
            writeln!(
                out,
                "restored;{};{};managed={}",
                short(&p.alt),
                p.owned,
                managed_before
            )?;
            let s = measure(&original, 5, -1, 0)?;
            writeln!(out, "final;{}", row(&original, &s))?;
            Ok(())
        })();
        restore.context("restore original")?;
        run.map_err(|_| anyhow::anyhow!("scan panic"))?
    })();
    writeln!(out, "end;{};{result:?}", start.elapsed().as_millis())?;
    result
}
