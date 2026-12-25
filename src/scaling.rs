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
fn measure_stage<T>(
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
                     list: &[String],
                     retry: u64|
         -> Result<Vec<Series>> {
            ensure!(active(&p.root)?.is_none(), "main profile changed");
            let t = Instant::now();
            let tests = p.batch(&opt, list, retry)?;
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
            let mut history = vec![];
            let mut ranked = vec![];
            measure_stage(&mut out, width, "scan", |f| {
                for (idx, list) in names.chunks(width).enumerate() {
                    let tests = batch(f, width, "scan", idx, list, retry_budget(&history))?;
                    for (a, s) in list.iter().zip(tests) {
                        if score(&s) >= 0 {
                            ranked.push((score(&s), a));
                            history.push(med(&s[0]).max(med(&s[1])));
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
                    let s = opt.test(&p.root, a, route::Lane::new(0, 1)?, 10, 5500)?;
                    writeln!(
                        f,
                        "row;{width};final;{id};0;{};{};{};{}",
                        short(a),
                        t.elapsed().as_millis(),
                        score(&s),
                        row(a, &s)
                    )?;
                    if score(&s) >= 0 {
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
                    batch(&mut out, width, phase, 0, &list, 2500)?;
                }
            }
            for a in good.iter().take(2).chain(bad.iter().take(2)) {
                batch(&mut out, 1, "repeat", 0, std::slice::from_ref(a), 2500)?;
            }
        }
        ensure!(active(&p.root)?.is_none());
        writeln!(out, "elapsed;{}", all.elapsed().as_millis())?;
        Ok(())
    })();
    writeln!(out, "end {result:?}")?;
    result
}
