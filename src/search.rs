use super::*;
use isolate::Options;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub width: usize,
    pub enabled: bool,
    pub auto: bool,
}
impl Settings {
    pub fn cycle(&mut self) {
        self.width = match self.width {
            1 => 2,
            2 => 4,
            _ => 1,
        };
    }
    pub fn load() -> Self {
        Self::parse(&read(home().join("search.txt")))
    }
    fn parse(s: &str) -> Self {
        let mut v = s.split_whitespace();
        Self {
            width: match v.next() {
                Some("1") => 1,
                Some("4" | "8") => 4,
                _ => 2,
            },
            enabled: v.next() == Some("1"),
            auto: v.next() == Some("1"),
        }
    }
    pub fn save(self) -> Result<()> {
        atomic(
            home().join("search.txt"),
            format!("{} {} {}", self.width, self.enabled as u8, self.auto as u8),
        )
    }
}
fn unhealthy(s: &Series) -> bool {
    score(s) < 0 || s[2].contains(&-1) || med(&s[2]) > 200 || med(&s[0]).max(med(&s[1])) >= 600
}
fn better(old: &Series, new: &Series) -> bool {
    if score(new) < 0 || new[2].contains(&-1) || new[3..5].iter().any(|v| v.contains(&-1)) {
        return false;
    }
    for (i, limit) in [600, 600, 201].into_iter().enumerate() {
        let a = med(&old[i]);
        let b = med(&new[i]);
        if !old[i].contains(&-1) && a >= limit && b * 5 > a * 4 {
            return false;
        }
        if a < limit && b >= limit {
            return false;
        }
    }
    unhealthy(old) && (score(old) < 0 || old[2].contains(&-1) || score(new) * 10 <= score(old) * 9)
}
pub fn pending() -> P {
    vault().join("replacement.txt")
}
fn fresh() -> bool {
    fs::metadata(pending())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < ms(900000))
}
pub fn snapshot(name: &str, s: &Series) -> String {
    format!(
        "100\n{} · мониторинг · {}\n{}\n{}",
        short(name),
        grade(s),
        row(name, s),
        clock()
    )
}
pub fn tick(publish: impl FnOnce(String)) -> Result<()> {
    if !Settings::load().enabled {
        return Ok(());
    }
    let mut p = Profile::load()?;
    let Some(pid) = active(&p.root)? else {
        return Ok(());
    };
    p.detect()?;
    for attempt in 0..2 {
        let s = routed(&p.alt, 1, -1, 0, 5500, None)?;
        if active(&p.root)? != Some(pid) || !Settings::load().enabled {
            return Ok(());
        }
        let bad = unhealthy(&s);
        if bad && attempt == 0 {
            thread::sleep(ms(1500));
            continue;
        }
        let result = snapshot(&p.alt, &s);
        if let Err(e) = atomic(home().join("rust-result.txt"), &result) {
            log(home().join("watch.log"), &e.to_string());
        }
        publish(result);
        if !bad {
            return Ok(());
        }
        break;
    }
    if Settings::load().enabled && online() {
        dispatch("watch")?
    }
    Ok(())
}

// A lane keeps the same port interval until the entire preliminary scan ends.
// Only assignment and result publication hold the lock, not network operations.
fn schedule(
    names: &[String],
    width: usize,
    probe: impl Fn(usize, route::Lane, u64) -> Result<Series> + Sync,
    progress: impl Fn(usize, usize) + Sync,
) -> Result<Vec<Series>> {
    ensure!(!names.is_empty() && matches!(width, 1 | 2 | 4));
    let state = Mutex::new((0usize, 0usize, Vec::<i32>::new(), false));
    let mut samples = vec![Series::default(); names.len()];
    thread::scope(|scope| -> Result<()> {
        let mut workers = Vec::new();
        for slot in 0..width.min(names.len()) {
            let lane = route::Lane::new(slot, width)?;
            let (state, probe, progress) = (&state, &probe, &progress);
            workers.push(scope.spawn(move || -> Result<Vec<(usize, Series)>> {
                let mut out = vec![];
                loop {
                    let (i, budget) = {
                        let mut q = state.lock().unwrap();
                        if q.3 || q.0 == names.len() {
                            break;
                        }
                        cancelled()?;
                        let i = q.0;
                        q.0 += 1;
                        (i, retry_budget(&q.2))
                    };
                    let r = probe(i, lane, budget);
                    let mut q = state.lock().unwrap();
                    let s = r.map_err(|e| {
                        q.3 = true;
                        e.context(short(&names[i]).to_owned())
                    })?;
                    if q.3 {
                        break;
                    }
                    if score(&s) >= 0 {
                        q.2.push(med(&s[0]).max(med(&s[1])));
                    }
                    q.1 += 1;
                    progress(q.1, i);
                    out.push((i, s));
                }
                Ok(out)
            }));
        }
        for worker in workers {
            for (i, s) in worker
                .join()
                .map_err(|_| anyhow::anyhow!("ошибка потока проверки"))??
            {
                samples[i] = s;
            }
        }
        Ok(())
    })?;
    Ok(samples)
}

fn comparison(names: &[String], samples: &[Series]) -> Result<String> {
    ensure!(
        !names.is_empty() && names.len() == samples.len(),
        "неполный подбор"
    );
    for (name, s) in names.iter().zip(samples) {
        let n = s[0].len();
        ensure!(
            matches!(n, 2 | 3 | 10) && s[1].len() == n && s[2].len() == n,
            "{} · неполный замер, предыдущая история сохранена",
            short(name)
        );
    }
    Ok(names
        .iter()
        .zip(samples)
        .map(|(a, s)| row(a, s))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn save_comparison(
    dir: &Path,
    pool: &mut Pool,
    names: &[String],
    samples: &[Series],
    connected: bool,
) -> Result<()> {
    // Infrastructure failures must never count as a failed network probe.
    let text = comparison(names, samples)?;
    cancelled()?;
    let file = dir.join("comparison.txt");
    let previous = match fs::read(&file) {
        Ok(data) => Some(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    pool.finish(
        names
            .iter()
            .zip(samples.iter().map(|s| score(s) < 0))
            .collect(),
        connected,
    );
    atomic(file.clone(), text)?;
    if let Err(e) = pool.save_in(dir) {
        if let Some(data) = previous {
            atomic(file, data)?;
        } else {
            fs::remove_file(file)?;
        }
        return Err(e);
    }
    Ok(())
}

impl Profile {
    pub(super) fn batch(
        &self,
        options: &Options,
        names: &[String],
        retry: u64,
    ) -> Result<Vec<Series>> {
        ensure!((1..=route::MAX).contains(&names.len()));
        let pid = active(&self.root)?;
        ensure!(
            pid.is_none_or(isolate::managed),
            "для изоляции один раз перезапустите zapret через трей"
        );
        let samples = thread::scope(|scope| {
            let workers: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    scope.spawn(move || {
                        options.test(
                            &self.root,
                            name,
                            route::Lane::new(i, names.len())?,
                            3,
                            retry,
                        )
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| {
                    w.join()
                        .map_err(|_| anyhow::anyhow!("ошибка потока проверки"))?
                })
                .collect::<Result<Vec<_>>>()
        })?;
        ensure!(active(&self.root)? == pid, "основной профиль изменился");
        Ok(samples)
    }
    fn verify_winner(&self, a: &str, previous: Option<&Series>, reason: &str) -> Result<()> {
        let pid = active(&self.root)?.context("профиль остановлен")?;
        let token = isolate::identity(pid)?;
        let s = routed(a, if previous.is_some() { 5 } else { 3 }, -1, 0, 5500, None)?;
        ensure!(
            active(&self.root)? == Some(pid) && isolate::identity(pid)? == token,
            "профиль изменился во время проверки победителя"
        );
        ensure!(
            score(&s) >= 0 && previous.is_none_or(|old| better(old, &s)),
            "проверка после переключения не пройдена"
        );
        self.complete(&s, reason)
    }
    fn switch_verified(&mut self, a: &str, previous: Option<&Series>) -> Result<()> {
        cancelled()?;
        let reason = if previous.is_some() {
            "замена выполнена"
        } else {
            "Подбор завершён"
        };
        let old = self.alt.clone();
        let running = active(&self.root)?.is_some();
        let switch = !running || old != a;
        if switch {
            self.stop()?;
        }
        let result = (|| {
            if switch {
                self.start(a)?;
            }
            self.verify_winner(a, previous, reason)
        })();
        if let Err(e) = result {
            if switch && running {
                if let Err(recovery) = self.restore_profile(&old) {
                    bail!("{e:#} · восстановление {}: {recovery:#}", short(&old));
                }
            } else if switch && active(&self.root)? == Some(self.owned) {
                self.stop()?;
            }
            return Err(e);
        }
        Ok(())
    }
    fn native_sample(&mut self, a: &str, n: usize, p: i32, budget: u64) -> Result<Series> {
        cancelled()?;
        self.stop()?;
        // Use the original profile BAT. Sequential scans require no port exclusions.
        self.launch_profile(a, false)?;
        let s = measure_with_retry(a, n, p, if n == 10 { 10 } else { 2 }, budget)?;
        ensure!(
            active(&self.root)? == Some(self.owned),
            "{} · процесс остановлен во время проверки",
            short(a)
        );
        Ok(s)
    }
    pub(super) fn run_search(&mut self, mode: &str, width: usize) -> Result<()> {
        let mut list = profiles(&self.root);
        if !matches!(mode, "quick" | "scan" | "connected") {
            let a = list
                .iter()
                .find(|a| short(a) == mode)
                .context("профиль недоступен")?;
            self.stop()?;
            self.start(a)?;
            let s = measure(a, 5, 8, 80)?;
            return self.complete(&s, "Выбран вручную");
        }
        let quick = mode == "quick";
        let keep = mode == "connected";
        let mut pool = Pool::load(&list);
        pool.select(&mut list, mode);
        if quick {
            list = shortlist(&list, &self.alt, &read(vault().join("comparison.txt")));
        }
        ensure!(!list.is_empty(), "нет доступных профилей");
        let primary = active(&self.root)?;
        if keep {
            ensure!(
                primary
                    .context("сначала запустите zapret через трей")
                    .is_ok_and(isolate::managed),
                "для изоляции один раз запустите или перезапустите zapret через трей"
            );
        }
        let opt = if keep || width > 1 {
            let opt = Options::load(&self.root)?;
            // Only a regular search may prepare a legacy instance for isolation.
            if primary.is_some_and(|pid| !isolate::managed(pid)) {
                cancelled()?;
                let old = self.alt.clone();
                self.stop()?;
                self.start(&old)?;
                ensure!(
                    active(&self.root)?.is_some_and(isolate::managed),
                    "изоляция недоступна · используйте поиск в один поток"
                );
            }
            Some(opt)
        } else {
            None
        };
        let original = active(&self.root)?.map(isolate::identity).transpose()?;
        let verify = |profile: &Profile| -> Result<()> {
            cancelled()?;
            if opt.is_some() {
                let current = active(&profile.root)?.map(isolate::identity).transpose()?;
                ensure!(current == original, "основной профиль изменился");
            }
            Ok(())
        };
        let total = list.len();
        report(3, &format!("подбор ×{width} · профилей: {total}"), "");
        let mut samples = if let Some(opt) = &opt {
            verify(self)?;
            schedule(
                &list,
                width,
                |i, lane, budget| opt.test(&self.root, &list[i], lane, 3, budget),
                |done, i| {
                    report(
                        4 + (57 * done / total) as i32,
                        &format!("подбор ×{width} · {done} из {total} · {}", short(&list[i])),
                        "",
                    )
                },
            )?
        } else {
            let mut out = Vec::with_capacity(total);
            let mut history = vec![];
            for (i, a) in list.iter().enumerate() {
                let p = 4 + (57 * i / total) as i32;
                report(
                    p,
                    &format!("Подбор {} из {total} · {}", i + 1, short(a)),
                    "",
                );
                let s = self.native_sample(a, 3, p, retry_budget(&history))?;
                if score(&s) >= 0 {
                    history.push(med(&s[0]).max(med(&s[1])));
                }
                out.push(s);
            }
            out
        };
        verify(self)?;
        let mut order: Vec<_> = (0..samples.len())
            .filter(|&i| score(&samples[i]) >= 0)
            .collect();
        order.sort_by_key(|&i| score(&samples[i]));
        let mut finals = vec![];
        for i in order {
            verify(self)?;
            if !quick {
                let p = 64 + 10 * finals.len() as i32;
                report(p, &format!("финал · {}", short(&list[i])), "");
                samples[i] = if let Some(opt) = &opt {
                    opt.test(&self.root, &list[i], route::Lane::new(0, 1)?, 10, 5500)?
                } else {
                    self.native_sample(&list[i], 10, p, 5500)?
                };
            }
            if score(&samples[i]) >= 0 {
                finals.push(i);
            }
            if finals.len() == 3 {
                break;
            }
        }
        verify(self)?;
        if !quick {
            save_comparison(&vault(), &mut pool, &list, &samples, !finals.is_empty())?;
        }
        let i = finals
            .into_iter()
            .min_by_key(|&i| score(&samples[i]))
            .context("нет подходящего профиля")?;
        report(
            96,
            &format!("проверяю победителя · {}", short(&list[i])),
            "",
        );
        verify(self)?;
        if opt.is_none() {
            // A native finalist is started with its original BAT. Even if the
            // last finalist wins, prepare it for the next Wi-Fi scan / watch.
            if self.alt != list[i] || !active(&self.root)?.is_some_and(isolate::managed) {
                self.stop()?;
                self.start(&list[i])?;
            }
            return self.verify_winner(
                &list[i],
                None,
                if quick {
                    "Быстрый подбор завершён"
                } else {
                    "Подбор завершён"
                },
            );
        }
        self.switch_verified(&list[i], None)
    }
    pub fn watch(&mut self, manual: bool) -> Result<()> {
        let cfg = Settings::load();
        ensure!(
            cfg.enabled && !(manual && cfg.auto),
            "режим мониторинга изменён"
        );
        let pid = active(&self.root)?.context("профиль остановлен")?;
        ensure!(
            isolate::managed(pid),
            "перезапустите zapret через трей для изоляции"
        );
        let id = isolate::identity(pid)?;
        let saved = read(pending());
        let candidate = saved
            .split_once('\n')
            .filter(|(token, _)| *token == id && fresh())
            .map(|(_, a)| a.to_string());
        if !manual && !cfg.auto && candidate.is_some() {
            report(100, "ожидание замены", "");
            return Ok(());
        }
        let opt = Options::load(&self.root)?;
        let mut list = profiles(&self.root);
        let pool = Pool::load(&list);
        list.retain(|a| a != &self.alt);
        if manual {
            let a = candidate.context("нет актуальной замены")?;
            ensure!(list.contains(&a), "профиль недоступен");
            list = vec![a];
        } else {
            pool.select(&mut list, "watch");
            let best = shortlist(&list, &self.alt, &read(vault().join("comparison.txt")));
            list.sort_by_key(|a| best.iter().position(|v| v == a).unwrap_or(usize::MAX));
        }
        let old = routed(&self.alt, 3, -1, 0, 5500, None)?;
        if !unhealthy(&old) {
            let _ = fs::remove_file(pending());
            report(100, "соединение восстановилось", "");
            return Ok(());
        }
        for names in list.chunks(cfg.width) {
            ensure!(Settings::load() == cfg, "настройки изменены");
            let tests = self.batch(&opt, names, 5500)?;
            let mut good: Vec<_> = names
                .iter()
                .zip(tests)
                .filter(|(_, s)| better(&old, s))
                .collect();
            good.sort_by_key(|(_, s)| score(s));
            for (a, _) in good {
                let confirm = opt.test(&self.root, a, route::Lane::new(0, 1)?, 5, 5500)?;
                let current = routed(&self.alt, 5, -1, 0, 5500, None)?;
                if !better(&current, &confirm) {
                    continue;
                }
                ensure!(
                    Settings::load() == cfg && active(&self.root)? == Some(pid),
                    "профиль или настройки изменились"
                );
                if !manual && !cfg.auto {
                    atomic(pending(), format!("{id}\n{a}"))?;
                    report(100, &format!("замена готова · {}", short(a)), "");
                    return Ok(());
                }
                if !manual {
                    report(90, &format!("найдена замена · {}", short(a)), "");
                    thread::sleep(ms(2400));
                }
                ensure!(
                    Settings::load() == cfg && active(&self.root)? == Some(pid),
                    "профиль или настройки изменились"
                );
                let _ = fs::remove_file(pending());
                return self.switch_verified(a, Some(&current));
            }
        }
        let _ = fs::remove_file(pending());
        if manual {
            bail!("кандидат не прошёл перепроверку")
        }
        report(100, "лучшей замены нет", "");
        Ok(())
    }
}
#[test]
fn replacement_thresholds() {
    let s = |t: &str| parse(&format!("ALT|3|110,120,130|110,120,130|{t}"));
    let ok = s("60,65,68");
    assert!(!unhealthy(&ok));
    assert!(better(&s("350,360,400"), &ok));
    assert!(!better(&s("350,360,400"), &s("345,355,398")));
    assert!(!better(&ok, &s("-1,20,30")));
    let mut broken = ok.clone();
    broken[1][0] = -1;
    assert!(better(&broken, &ok));
    assert!(!better(&ok, &broken));
    let mut cdn = ok.clone();
    cdn[3] = vec![-1];
    assert!(!better(&broken, &cdn));
    assert_eq!(
        Settings::parse("1 1 0"),
        Settings {
            width: 1,
            enabled: true,
            auto: false
        }
    );
    assert_eq!(
        Settings::parse("2 1 1"),
        Settings {
            width: 2,
            enabled: true,
            auto: true
        }
    );
    for n in [1, 2, 4] {
        let cfg = Settings::parse(&format!("{n} 1 0"));
        assert_eq!(cfg.width, n);
        assert!(cfg.enabled && !cfg.auto);
    }
    assert_eq!(Settings::parse("8 1 1"), Settings::parse("4 1 1"));
    assert_eq!(Settings::parse("9 0 0").width, 2);
    assert_eq!(Settings::parse("").width, 2);
    assert!(!Settings::parse("").enabled);
}
#[test]
#[ignore]
fn isolated_pair() -> Result<()> {
    ensure!(unsafe { IsUserAnAdmin() } != 0);
    let p = Profile::load()?;
    ensure!(active(&p.root)?.is_none(), "active profile");
    let options = Options::load(&p.root)?;
    let names = [
        "general (ALT5)".to_owned(),
        "general (FAKE TLS AUTO ALT)".to_owned(),
    ];
    let t = Instant::now();
    let data = p.batch(&options, &names, 5500)?;
    for (a, s) in names.iter().zip(&data) {
        println!("{}", row(a, s));
    }
    println!("elapsed {:?}", t.elapsed());
    ensure!(active(&p.root)?.is_none());
    ensure!(data.iter().any(|s| score(s) >= 0), "нет рабочего профиля");
    Ok(())
}
#[test]
#[ignore]
fn isolated_transport() -> Result<()> {
    ensure!(active(&Profile::load()?.root)?.is_none());
    let route = route::Route::new(route::Lane::new(0, 1)?)?;
    let data = routed("probe", 3, -1, 0, 5500, Some(&route))?;
    println!("{}", row("probe", &data));
    ensure!(data[..3].iter().any(|s| med(s) >= 0));
    Ok(())
}
#[test]
#[ignore]
fn profile_matrix() -> Result<()> {
    ensure!(unsafe { IsUserAnAdmin() } != 0);
    let mut out = fs::File::create_new("matrix.log")?;
    let result = (|| -> Result<()> {
        let p = Profile::load()?;
        ensure!(active(&p.root)?.is_none(), "active profile");
        let opt = Options::load(&p.root)?;
        let names = profiles(&p.root);
        let all = Instant::now();
        let mut history = Vec::new();
        let mut sample = |phase: &str, batch: &[String], retry: u64| -> Result<Vec<Series>> {
            ensure!(active(&p.root)?.is_none(), "profile changed");
            let t = Instant::now();
            let tests = p.batch(&opt, batch, retry)?;
            for (slot, (a, s)) in batch.iter().zip(&tests).enumerate() {
                writeln!(
                    out,
                    "{phase};{};{slot};{};{};{retry};{};{}",
                    all.elapsed().as_millis(),
                    short(a),
                    t.elapsed().as_millis(),
                    score(s),
                    row(a, s)
                )?;
            }
            out.flush()?;
            Ok(tests)
        };
        let mut baseline = vec![];
        for a in &names {
            let s = sample("single", std::slice::from_ref(a), retry_budget(&history))?.remove(0);
            if score(&s) >= 0 {
                history.push(med(&s[0]).max(med(&s[1])))
            }
            baseline.push(s);
        }
        let mut good: Vec<_> = (0..names.len())
            .filter(|&i| score(&baseline[i]) >= 0)
            .collect();
        good.sort_by_key(|&i| score(&baseline[i]));
        let bad: Vec<_> = (0..names.len())
            .filter(|&i| score(&baseline[i]) < 0)
            .collect();
        let budget = retry_budget(&history);
        history.clear();
        for pair in names.chunks(2) {
            for s in sample("dual", pair, retry_budget(&history))? {
                if score(&s) >= 0 {
                    history.push(med(&s[0]).max(med(&s[1])))
                }
            }
        }
        if let (Some(&g), Some(&b)) = (good.first(), bad.first()) {
            let h = *good.get(1).unwrap_or(&g);
            let d = *bad.get(1).unwrap_or(&b);
            for (tag, i, j) in [
                ("GB", g, b),
                ("BG", b, g),
                ("GG", g, h),
                ("GGrev", h, g),
                ("BB", b, d),
                ("BBrev", d, b),
                ("sameG", g, g),
                ("sameB", b, b),
                ("GB2", h, d),
                ("BG2", d, h),
            ] {
                sample(tag, &[names[i].clone(), names[j].clone()], budget)?;
            }
            for i in [b, g, d, h] {
                sample("repeat", &names[i..=i], budget)?;
            }
        }
        ensure!(active(&p.root)?.is_none());
        Ok(())
    })();
    writeln!(out, "end {result:?}")?;
    result
}
// Revisit the union of the two shortlists from the preceding profile_matrix run.
// Reverse the order on the second pass to catch time-dependent winners.
#[test]
#[ignore]
fn finalist_matrix() -> Result<()> {
    ensure!(unsafe { IsUserAnAdmin() } != 0);
    let mut out = fs::File::create_new("finals.log")?;
    let result = (|| -> Result<()> {
        let p = Profile::load()?;
        ensure!(active(&p.root)?.is_none());
        let opt = Options::load(&p.root)?;
        let log = fs::read_to_string("matrix.log")?;
        let installed = profiles(&p.root);
        let mut names = vec![];
        for stage in ["single", "dual"] {
            let mut rows: Vec<_> = log
                .lines()
                .filter_map(|line| {
                    let cols: Vec<_> = line.split(';').collect();
                    if cols.len() != 8 || cols[0] != stage {
                        return None;
                    }
                    let score = cols[6].parse::<i32>().ok()?;
                    (score >= 0).then_some((score, cols[3]))
                })
                .collect();
            rows.sort_by_key(|r| r.0);
            for (_, name) in rows.into_iter().take(3) {
                let a = installed
                    .iter()
                    .find(|a| short(a) == name)
                    .context("unknown profile")?;
                if !names.contains(a) {
                    names.push(a.clone());
                }
            }
        }
        ensure!(!names.is_empty());
        let all = Instant::now();
        for pass in 0..2 {
            for j in 0..names.len() {
                let a = &names[if pass == 0 { j } else { names.len() - 1 - j }];
                let id = short(a);
                ensure!(active(&p.root)?.is_none());
                let t = Instant::now();
                let s = opt.test(&p.root, a, route::Lane::new(0, 1)?, 10, 5500)?;
                writeln!(
                    out,
                    "final{};{};0;{};{};5500;{};{}",
                    pass + 1,
                    all.elapsed().as_millis(),
                    id,
                    t.elapsed().as_millis(),
                    score(&s),
                    row(a, &s)
                )?;
                out.flush()?;
            }
        }
        ensure!(active(&p.root)?.is_none());
        Ok(())
    })();
    writeln!(out, "end {result:?}")?;
    result
}

#[test]
fn every_slot_is_reused_and_results_keep_input_order() {
    let names: Vec<_> = (0..19).map(|i| format!("ALT{i}")).collect();
    for width in [1, 2, 4] {
        let completed = Mutex::new(Vec::new());
        let (ready, wait) = std::sync::mpsc::channel();
        let wait = Mutex::new(wait);
        let data = schedule(
            &names,
            width,
            |i, lane, _| {
                assert_eq!(lane.count as usize, route::PORTS as usize / width);
                // A second wave must start before the slow first probe finishes.
                if width > 1 && i == 0 {
                    wait.lock().unwrap().recv_timeout(ms(3000)).unwrap();
                }
                if width > 1 && i == width {
                    ready.send(()).unwrap();
                }
                Ok(parse(&format!("ALT|3|{i},120,130|140,155,150|56,65,68")))
            },
            |n, i| completed.lock().unwrap().push((n, i)),
        )
        .unwrap();
        let done = completed.into_inner().unwrap();
        assert_eq!(done.len(), names.len());
        assert!(done.iter().enumerate().all(|(i, (k, _))| *k == i + 1));
        for (i, s) in data.iter().enumerate() {
            assert_eq!(s[0][0], i as i32);
        }
        if width > 1 {
            assert!(done.iter().position(|&(_, i)| i == 0).unwrap() > 0);
        }
    }
}

#[test]
fn aborted_schedule_cannot_return_partial_results() {
    let names = vec!["ALT".to_owned(); 19];
    for width in [1, 2, 4] {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let error = schedule(
            &names,
            width,
            |_, _, _| {
                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                bail!("start failed")
            },
            |_, _| panic!("error counted as measurement"),
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("ALT: start failed"));
        assert!((1..=width).contains(&calls.into_inner()));
    }
}

#[test]
fn launch_failure_cannot_overwrite_comparison_or_change_tickets() {
    let dir = env::temp_dir().join(format!("hz-lab-{}", stamp()));
    fs::create_dir(&dir).unwrap();
    let names = vec!["ALT8".to_string(), "ALT".to_string()];
    let mut pool = Pool::example();
    pool.save_in(&dir).unwrap();
    let file = dir.join("comparison.txt");
    let prior = "ALT|3|80,83,85|132,135,140|61,62,63";
    fs::write(&file, prior).unwrap();
    let before = fs::read(dir.join("pool.json")).unwrap();
    let valid = parse(prior);
    for broken in [
        vec![],
        vec![Series::default(); 2],
        vec![valid.clone(), Series::default()],
        vec![valid.clone()],
    ] {
        assert!(save_comparison(&dir, &mut pool, &names, &broken, true).is_err());
        assert_eq!(read(&file), prior);
        assert_eq!(fs::read(dir.join("pool.json")).unwrap(), before);
    }
    let bad = parse("ALT8|2|-1,-1|154,133|69,70");
    save_comparison(&dir, &mut pool, &names, &[bad, valid], true).unwrap();
    assert_eq!(read(&file).lines().count(), 2);
    assert_ne!(fs::read(dir.join("pool.json")).unwrap(), before);
    for file in ["pool.json", "comparison.txt"] {
        fs::remove_file(dir.join(file)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
