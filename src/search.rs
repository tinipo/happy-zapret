use super::*;
use isolate::Options;
#[cfg(test)]
mod finals_lab;
#[cfg(test)]
mod offline;
mod queue;
#[cfg(test)]
mod regression;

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
        let fields = (v.next(), v.next(), v.next(), v.next());
        // Retain two-field manual preferences. Never infer consent for an
        // automatic change from malformed input.
        let valid = matches!(
            fields,
            (
                Some("1" | "2" | "4" | "8"),
                Some("0" | "1"),
                None | Some("0" | "1"),
                None
            )
        );
        Self {
            width: match fields.0 {
                Some("1") => 1,
                Some("4" | "8") => 4,
                _ => 2,
            },
            enabled: valid && fields.1 == Some("1"),
            auto: valid && fields.2 == Some("1"),
        }
    }
    pub fn save(self) -> Result<()> {
        atomic(
            home().join("search.txt"),
            format!("{} {} {}", self.width, self.enabled as u8, self.auto as u8),
        )
    }
}
impl ProfileStats<'_> {
    pub(super) fn unhealthy(&self) -> bool {
        !self.critical_ok() || self.lanes[2].median > 200 || self.https_latency() >= 600
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replacement {
    Rejected,
    Compromise,
    Better,
}

// Even if an error invalidates the score, keep the old successful medians
// as the safety floor for both manual and automatic replacements.
fn replacement(old: &ProfileStats<'_>, new: &ProfileStats<'_>) -> Replacement {
    if !old.unhealthy()
        || !new.critical_ok()
        || old.samples[3..6]
            .iter()
            .zip(&new.samples[3..6])
            .any(|(a, b)| !a.is_empty() && b.is_empty())
        || old.samples[..3]
            .iter()
            .any(|v| v.len() != new.samples[0].len())
    {
        return Replacement::Rejected;
    }
    let mut improves_all = true;
    for ((original, candidate), limit) in old.lanes.iter().zip(new.lanes).zip([600, 600, 201]) {
        let a = original.median;
        let b = candidate.median;
        if b < 0
            || (a < limit && b >= limit)
            || (a >= limit && b > a)
            || (a >= 0 && b > a.saturating_add(a.max(100) / 2))
            || candidate.p95 > limit.max(original.p95.saturating_mul(2))
        {
            return Replacement::Rejected;
        }
        if a >= limit && i64::from(b) * 5 > i64::from(a) * 4 {
            improves_all = false;
        }
    }
    let broken = !old.critical_ok();
    if !new.unhealthy()
        && improves_all
        && (broken || i64::from(new.score) * 10 <= i64::from(old.score) * 9)
    {
        Replacement::Better
    } else if broken || new.score < old.score {
        Replacement::Compromise
    } else {
        Replacement::Rejected
    }
}

fn better(old: &Series, new: &Series) -> bool {
    replacement(&ProfileStats::new(old), &ProfileStats::new(new)) == Replacement::Better
}

#[cfg(test)]
fn unhealthy(s: &Series) -> bool {
    ProfileStats::new(s).unhealthy()
}

#[cfg(test)]
fn compromise(old: &Series, new: &Series) -> bool {
    replacement(&ProfileStats::new(old), &ProfileStats::new(new)) == Replacement::Compromise
}

// Compute a key once per candidate in this round. Keep input order for ties.
fn rank_candidates(
    samples: &[Series],
    indices: impl IntoIterator<Item = usize>,
) -> Vec<(usize, i32)> {
    let mut ranked: Vec<_> = indices
        .into_iter()
        .filter_map(|i| {
            let s = samples.get(i)?;
            let stats = ProfileStats::new(s);
            (stats.qualified(s[0].len()) && matches!(s[0].len(), 3 | 10 | 13 | 20)).then_some((
                i,
                stats.score,
                stats.unhealthy(),
            ))
        })
        .collect();
    ranked.sort_by_key(|&(_, cost, slow)| (slow, cost));
    ranked.into_iter().map(|(i, s, _)| (i, s)).collect()
}

fn preliminary_order(samples: &[Series]) -> Vec<usize> {
    let eligible = samples
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (s[0].len() == 3).then_some(i));
    rank_candidates(samples, eligible)
        .into_iter()
        .map(|(i, _)| i)
        .collect()
}

fn scan_progress(done: usize, total: usize) -> i32 {
    4 + i32::try_from(
        done.saturating_mul(57)
            .checked_div(total)
            .unwrap_or(0)
            .min(57),
    )
    .unwrap_or_default()
}

// Stage the whole batch before replacing any preliminary data. A failed
// queue must not leak a partial ranking. Preserve preliminary order on ties.
fn parallel_final(
    names: &[String],
    samples: &mut [Series],
    width: usize,
    probe: impl Fn(&str, route::Lane, &cancel::Token) -> Result<Series> + Sync,
    progress: impl Fn(usize, usize),
) -> Result<Vec<usize>> {
    ensure!(
        names.len() == samples.len() && matches!(width, 2 | 4),
        "неверный список финалистов"
    );
    let mut top = preliminary_order(samples);
    top.truncate(3);
    if top.is_empty() {
        return Ok(top);
    }
    let finalists = top
        .iter()
        .map(|&i| names.get(i).cloned().context("неизвестный финалист"))
        .collect::<Result<Vec<_>>>()?;
    let order: Vec<_> = (0..top.len()).collect();
    let batch = queue::run(
        &finalists,
        width,
        &order,
        |i, lane, token| {
            probe(
                finalists.get(i).context("финалист недоступен")?,
                lane,
                token,
            )
        },
        |_, _, _, _| Ok(None),
        |done, _| progress(done, top.len()),
    )?;
    for s in &batch.samples {
        check_attempt(s, 10)?;
    }
    for (i, s) in top.iter().copied().zip(batch.samples) {
        *samples.get_mut(i).context("нет строки финалиста")? = s;
    }
    top.retain(|&i| {
        samples
            .get(i)
            .is_some_and(|s| ProfileStats::new(s).qualified(10))
    });
    Ok(top)
}

// An early exit is valid only when a mandatory check actually failed.
// A truncated but otherwise clean result is an infrastructure error.
fn check_attempt(s: &Series, expected: usize) -> Result<()> {
    let n = s[0].len();
    ensure!(
        (2..=expected).contains(&n)
            && s[1].len() == n
            && s[2].len() == n
            && s[3..6].iter().all(|v| v.len() == 1)
            && s.iter().flatten().all(|v| (-1..=PROBE_LIMIT).contains(v))
            && (n == expected || !ProfileStats::new(s).critical_ok()),
        "неполный замер финалиста"
    );
    Ok(())
}

fn select_finalists(
    samples: &mut [Series],
    quick: bool,
    mut test: impl FnMut(usize, i32) -> Result<Series>,
) -> Result<Vec<usize>> {
    let mut finals = vec![];
    for (attempt, i) in preliminary_order(samples).into_iter().enumerate() {
        if attempt >= 3 && !finals.is_empty() {
            break;
        }
        let row = samples.get_mut(i).context("финалист недоступен")?;
        if !quick {
            let next = test(
                i,
                match attempt {
                    0 => 62,
                    1 => 69,
                    _ => 76,
                },
            )?;
            check_attempt(&next, 10)?;
            *row = next;
        }
        if quick || ProfileStats::new(row).qualified(10) {
            finals.push(i);
        }
    }
    Ok(finals)
}

fn close_pair(finals: &[usize], samples: &[Series]) -> Option<[usize; 2]> {
    let ranked = rank_candidates(samples, finals.iter().copied());
    let &[(a, first), (b, second), ..] = ranked.as_slice() else {
        return None;
    };
    (ProfileStats::new(samples.get(a)?).unhealthy()
        == ProfileStats::new(samples.get(b)?).unhealthy()
        && i64::from(second) * 100 <= i64::from(first) * 105)
        .then_some([a, b])
}

fn repeat_close(
    finals: &[usize],
    samples: &mut [Series],
    mut probe: impl FnMut(usize, i32) -> Result<Series>,
) -> Result<()> {
    let Some(pair) = close_pair(finals, samples) else {
        return Ok(());
    };
    for (i, p) in pair.into_iter().rev().zip([83, 89]) {
        let again = probe(i, p)?;
        check_attempt(&again, 3)?;
        let row = samples.get_mut(i).context("финалист недоступен")?;
        ensure!(
            ProfileStats::new(row).qualified(10),
            "неполный повтор финала"
        );
        for (dst, src) in row.iter_mut().zip(again) {
            dst.extend(src)
        }
    }
    Ok(())
}

#[cfg(test)]
fn choose_winner(
    samples: &mut [Series],
    quick: bool,
    probe: impl FnMut(usize, usize, i32) -> Result<Series>,
) -> Result<usize> {
    finish_contest(samples, quick, None, probe)
}

fn finish_contest(
    samples: &mut [Series],
    quick: bool,
    parallel: Option<Vec<usize>>,
    mut probe: impl FnMut(usize, usize, i32) -> Result<Series>,
) -> Result<usize> {
    let finals = match parallel {
        Some(ready) => ready,
        None => select_finalists(samples, quick, |i, p| probe(i, 10, p))?,
    };
    if quick {
        return finals.first().copied().context("нет подходящего профиля");
    }
    repeat_close(&finals, samples, |i, p| probe(i, 3, p))?;
    if let Some(&(i, _)) = rank_candidates(samples, finals).first() {
        return Ok(i);
    }
    // No viable finalist, including two leaders lost during the repeat.
    // Failed full attempts can never re-enter as three-round reserves.
    for i in preliminary_order(samples) {
        let next = probe(i, 10, 89)?;
        check_attempt(&next, 10)?;
        let row = samples.get_mut(i).context("резерв недоступен")?;
        *row = next;
        if ProfileStats::new(row).qualified(10) {
            return Ok(i);
        }
    }
    bail!("нет подходящего профиля")
}

pub fn pending() -> P {
    vault().join("replacement.txt")
}
#[cfg(test)]
pub fn snapshot(name: &str, s: &Series) -> String {
    snapshot_from_stats(name, &ProfileStats::new(s))
}
fn snapshot_from_stats(name: &str, stats: &ProfileStats<'_>) -> String {
    format!(
        "100\n{} · мониторинг · {}\n{}\n{}",
        short(name),
        stats.grade(),
        row(name, stats.samples),
        clock()
    )
}
mod monitor;
#[cfg(feature = "terminal")]
pub(crate) use monitor::decline_offer;
pub use monitor::tick;
pub(crate) use monitor::{
    expire_offer, offer_for_ui, pending_ticket, review_offer, worker_mode, OfferTicket,
};

#[cfg(test)]
fn schedule(
    names: &[String],
    width: usize,
    probe: impl Fn(usize, route::Lane) -> Result<Series> + Sync,
    progress: impl Fn(usize, usize),
) -> Result<Vec<Series>> {
    Ok(queue::run(
        names,
        width,
        &(0..names.len()).collect::<Vec<_>>(),
        |i, lane, _| probe(i, lane),
        |_, _, _, _| Ok(None),
        progress,
    )?
    .samples)
}

fn comparison(names: &[String], samples: &[Series]) -> Result<String> {
    ensure!(
        !names.is_empty() && names.len() == samples.len(),
        "неполный подбор"
    );
    for (name, s) in names.iter().zip(samples) {
        let n = s[0].len();
        ensure!(
            s[3..6].iter().all(|v| !v.is_empty()),
            "{} · отсутствуют обязательные проверки",
            short(name)
        );
        ensure!(
            (matches!(n, 3 | 10 | 13 | 20)
                || (matches!(n, 2 | 4..=9 | 12) && !ProfileStats::new(s).critical_ok()))
                && s[1].len() == n
                && s[2].len() == n,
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
    finish: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // Infrastructure failures must never count as a failed network probe.
    let text = comparison(names, samples)?;
    cancelled()?;
    let mut next = pool.clone();
    recovery::commit_history(dir, || {
        // Admission stays conservative. A queued profile, however, has to
        // pass all mandatory checks before it rejoins the active list.
        let outcomes = names
            .iter()
            .zip(samples)
            .map(|(name, s)| {
                let stats = ProfileStats::new(s);
                let failed =
                    stats.score < 0 || (next.contains(short(name)) && !stats.qualified(s[0].len()));
                (name, failed)
            })
            .collect();
        next.finish(outcomes, true);
        atomic(dir.join("comparison.txt"), text)?;
        next.save_in(dir)?;
        finish()
    })?;
    *pool = next;
    Ok(())
}

#[derive(Clone, Copy)]
enum Verification<'a> {
    Search(&'a Series),
    Watch(&'a Series),
    Manual,
}
impl Verification<'_> {
    fn rounds(self) -> usize {
        match self {
            Self::Watch(_) | Self::Manual => 5,
            Self::Search(_) => 3,
        }
    }
    fn check(self, actual: &Series) -> Result<()> {
        let stats = ProfileStats::new(actual);
        for (i, (name, values)) in NAMES.iter().zip(&actual[..6]).enumerate() {
            ensure!(
                !values.is_empty()
                    && values.len() == if i >= 3 { 1 } else { self.rounds() }
                    && values.iter().all(|&v| (0..=PROBE_LIMIT).contains(&v)),
                "{} · ошибка после переключения",
                name
            );
        }
        match self {
            Self::Manual => {}
            Self::Watch(old) => ensure!(better(old, actual), "замена не подтвердила улучшение"),
            Self::Search(expected) => {
                let reference = ProfileStats::new(expected);
                ensure!(
                    matches!(expected[0].len(), 3 | 10 | 13 | 20)
                        && reference.qualified(expected[0].len()),
                    "неполный исходный замер победителя"
                );
                for (((target, observed), limit), name) in reference
                    .lanes
                    .iter()
                    .zip(stats.lanes)
                    .zip([600, 600, 201])
                    .zip(NAMES)
                {
                    let before = target.median;
                    let now = observed.median;
                    ensure!(
                        before >= 0
                            && !(now >= limit
                                && (before < limit || now > before.saturating_add(before / 2))),
                        "{} · вместо {} мс получено {} мс",
                        name,
                        before,
                        now
                    );
                }
            }
        }
        Ok(())
    }
}

// A full process scan is valid only outside a batch. While it runs, other
// lanes legitimately have extra winws2 processes. Check only the original
// PID and its creation time here. The coordinator checks exclusivity again
// after every worker has exited, before any decision or publication.
fn verify_primary(pid: Option<u32>, expected: Option<&str>) -> Result<()> {
    cancelled()?;
    ensure!(
        pid.map(isolate::identity).transpose()?.as_deref() == expected,
        "основной профиль изменился"
    );
    Ok(())
}

#[test]
fn primary_identity_is_independent_of_parallel_workers() -> Result<()> {
    let pid = std::process::id();
    let identity = isolate::identity(pid)?;
    verify_primary(Some(pid), Some(&identity))?;
    verify_primary(None, None)?;
    assert!(verify_primary(Some(pid), Some("old creation time")).is_err());
    assert!(verify_primary(None, Some(&identity)).is_err());
    Ok(())
}

impl Profile {
    #[cfg(test)]
    pub(super) fn batch(&self, options: &Options, names: &[String]) -> Result<Vec<Series>> {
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
                        options.test(&self.root, name, route::Lane::new(i, names.len())?, 3)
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
    fn verify_winner(&self, a: &str, verification: Verification<'_>) -> Result<Series> {
        cancelled()?;
        let pid = active(&self.root)?.context("профиль остановлен")?;
        let token = isolate::identity(pid)?;
        let (base, step) = if matches!(verification, Verification::Manual) {
            (8, 80)
        } else {
            (-1, 0)
        };
        let s = measure(a, verification.rounds(), base, step)?;
        ensure!(
            active(&self.root)? == Some(pid) && isolate::identity(pid)? == token,
            "профиль изменился во время проверки победителя"
        );
        verification
            .check(&s)
            .with_context(|| format!("{} · проверка не пройдена", short(a)))?;
        Ok(s)
    }
    fn switch_verified(&mut self, a: &str, expected: &Series) -> Result<Series> {
        cancelled()?;
        if self.alt != a || active(&self.root)?.is_none() {
            self.stop()?;
            self.start(a)?;
        }
        self.verify_winner(a, Verification::Search(expected))
    }

    fn native_sample(&mut self, a: &str, n: usize, p: i32) -> Result<Series> {
        cancelled()?;
        self.stop()?;
        // Use the original profile BAT. Sequential scans require no port exclusions.
        self.launch_profile(a, false)?;
        let s = routed_with(
            a,
            ProbePlan::Candidate(n),
            p,
            if n == 10 { 6 } else { 2 },
            None,
            &cancel::USER,
        )?;
        ensure!(
            active(&self.root)? == Some(self.owned),
            "{} · процесс остановлен во время проверки",
            short(a)
        );
        Ok(s)
    }
    pub(super) fn run_search(&mut self, mode: &str, width: usize) -> Result<()> {
        self.search_profiles(mode, width, profiles(&self.root), false)
    }

    pub(super) fn recover_startup(&mut self, width: usize) -> Result<()> {
        let list = login::alternatives(profiles(&self.root), &self.alt)?;
        self.search_profiles("scan", width, list, true)
    }

    fn search_profiles(
        &mut self,
        mode: &str,
        width: usize,
        mut list: Vec<String>,
        recovering: bool,
    ) -> Result<()> {
        if !matches!(mode, "quick" | "scan" | "connected") {
            let a = list
                .iter()
                .find(|a| short(a) == mode)
                .context("профиль недоступен")?;
            if self.alt != *a || active(&self.root)?.is_none() {
                self.stop()?;
                self.start(a)?;
            }
            report(8, "Проверяю выбранный профиль", "");
            let s = self.verify_winner(a, Verification::Manual)?;
            return self.complete(&s, "Выбран вручную");
        }
        let quick = mode == "quick";
        let keep = mode == "connected";
        let mut pool = if quick || recovering {
            Pool::load(&list)
        } else {
            Pool::for_scan(&list)?
        };
        pool.select(&mut list, mode);
        if quick {
            list = shortlist(&list, &self.alt, &read(vault().join("comparison.txt")));
        }
        ensure!(!list.is_empty(), "нет доступных профилей");
        let primary = active(&self.root)?;
        ensure!(!recovering || primary.is_none(), "профиль изменён извне");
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
        let owner = active(&self.root)?;
        let original = owner.map(isolate::identity).transpose()?;
        if let Some(guard) = &self.guard {
            guard.check(original.as_deref())?;
        }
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
            let mut timings = queue::Timings::load(&self.root);
            let order = if width > 1 {
                timings.order(&list, &[])
            } else {
                (0..total).collect()
            };
            let batch = queue::run(
                &list,
                width,
                &order,
                |i, lane, token| {
                    verify_primary(owner, original.as_deref())?;
                    opt.test_with(
                        &self.root,
                        list.get(i).context("профиль недоступен")?,
                        lane,
                        3,
                        token,
                    )
                },
                |_, _, _, _| Ok(None),
                |done, i| {
                    report(
                        scan_progress(done, total),
                        &format!(
                            "подбор ×{width} · {done} из {total} · {}",
                            list.get(i).map_or("—", |s| short(s))
                        ),
                        "",
                    )
                },
            )?;
            verify(self)?;
            if let Err(e) = timings.save(&list, &batch.elapsed) {
                log(
                    vault().join("service.log"),
                    &format!("История времени: {e}"),
                );
            }
            batch.samples
        } else {
            let mut out = Vec::with_capacity(total);
            for (i, a) in list.iter().enumerate() {
                let p = scan_progress(i, total);
                report(
                    p,
                    &format!("Подбор {} из {total} · {}", i.saturating_add(1), short(a)),
                    "",
                );
                let s = self.native_sample(a, 3, p)?;
                out.push(s);
            }
            out
        };
        verify(self)?;
        let parallel = if let Some(options) = opt.as_ref().filter(|_| width > 1 && !quick) {
            report(62, "Проверяю финалистов", "");
            let top = parallel_final(
                &list,
                &mut samples,
                width,
                |name, lane, token| {
                    verify_primary(owner, original.as_deref())?;
                    options.test_with(&self.root, name, lane, 10, token)
                },
                |done, count| {
                    report(
                        match done {
                            1 => 69,
                            2 => 76,
                            _ => 82,
                        },
                        &format!("финал · {done} из {count}"),
                        "",
                    )
                },
            )?;
            verify(self)?;
            Some(top)
        } else {
            None
        };
        let i = finish_contest(&mut samples, quick, parallel, |i, n, p| {
            verify(self)?;
            let stage = if n == 3 {
                "повтор финала"
            } else {
                "финал"
            };
            let name = list.get(i).context("финалист недоступен")?;
            report(p, &format!("{stage} · {}", short(name)), "");
            if let Some(opt) = &opt {
                opt.test(&self.root, name, route::Lane::new(0, 1)?, n)
            } else {
                self.native_sample(name, n, p)
            }
        })?;
        verify(self)?;
        let winner = list.get(i).context("профиль победителя недоступен")?;
        let expected = samples.get(i).context("нет замера победителя")?;
        report(96, &format!("проверяю победителя · {}", short(winner)), "");
        verify(self)?;
        let verified = if opt.is_none() {
            if self.alt != *winner || !active(&self.root)?.is_some_and(isolate::managed) {
                self.stop()?;
                self.start(winner)?;
            }
            self.verify_winner(winner, Verification::Search(expected))?
        } else {
            self.switch_verified(winner, expected)?
        };
        if recovering {
            // A partial recovery must not replace the last full comparison
            // or count the failed startup against the user's pool.
            self.complete(&verified, "Подключение восстановлено")
        } else if quick {
            self.complete(&verified, "Быстрый подбор завершён")
        } else {
            let dir = vault();
            save_comparison(&dir, &mut pool, &list, &samples, || {
                self.complete(&verified, "Подбор завершён")
            })
        }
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
fn legacy_monitoring_settings_preserve_manual_mode_and_disabled_state() {
    for (saved, width) in [("1", 1), ("2", 2), ("4", 4), ("8", 4)] {
        let manual = Settings::parse(&format!("{saved} 1 0\r\n"));
        assert!(manual.enabled && !manual.auto);
        assert_eq!(manual.width, width);
        assert_eq!(Settings::parse(&format!("{saved} 1")), manual);
        for preference in ["0", "1"] {
            let disabled = Settings::parse(&format!("{saved} 0 {preference}"));
            assert!(!disabled.enabled);
            assert_eq!(disabled.auto, preference == "1");
        }
    }
    for bad in [
        "? 1 1",
        "3 1 1",
        "2 1 1 1",
        "2 1 x",
        "2 1 1\n2 0 0",
        "4 ? 1",
    ] {
        let cfg = Settings::parse(bad);
        assert!(!cfg.enabled && !cfg.auto, "{bad}");
    }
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
    let data = p.batch(&options, &names)?;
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
    let data = routed_with(
        "probe",
        ProbePlan::Candidate(3),
        -1,
        0,
        Some(&route),
        &cancel::USER,
    )?;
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
        let mut sample = |phase: &str, batch: &[String]| -> Result<Vec<Series>> {
            ensure!(active(&p.root)?.is_none(), "profile changed");
            let t = Instant::now();
            let tests = p.batch(&opt, batch)?;
            for (slot, (a, s)) in batch.iter().zip(&tests).enumerate() {
                writeln!(
                    out,
                    "{phase};{};{slot};{};{};{PROBE_MS};{};{}",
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
        let mut good = vec![];
        let mut bad = vec![];
        for (i, a) in names.iter().enumerate() {
            let s = sample("single", std::slice::from_ref(a))?.remove(0);
            let stats = ProfileStats::new(&s);
            if stats.score >= 0 {
                good.push((i, stats.score));
            } else {
                bad.push(i);
            }
        }
        good.sort_by_key(|&(_, cost)| cost);
        for pair in names.chunks(2) {
            sample("dual", pair)?;
        }
        if let (Some(&(g, _)), Some(&b)) = (good.first(), bad.first()) {
            let h = good.get(1).map_or(g, |&(i, _)| i);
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
                sample(tag, &[names[i].clone(), names[j].clone()])?;
            }
            for i in [b, g, d, h] {
                sample("repeat", &names[i..=i])?;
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
                let s = opt.test(&p.root, a, route::Lane::new(0, 1)?, 10)?;
                writeln!(
                    out,
                    "final{};{};0;{};{};{PROBE_MS};{};{}",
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
            |i, lane| {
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
            |_, _| {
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
    let valid = parse(&format!("{prior}|80|91|103"));
    for broken in [
        vec![],
        vec![Series::default(); 2],
        vec![valid.clone(), Series::default()],
        vec![valid.clone()],
    ] {
        assert!(save_comparison(&dir, &mut pool, &names, &broken, || panic!(
            "incomplete scan"
        ))
        .is_err());
        assert_eq!(read(&file), prior);
        assert_eq!(fs::read(dir.join("pool.json")).unwrap(), before);
    }
    let bad = parse("ALT8|2|-1,-1|154,133|69,70|90|70|110");
    let complete = [bad, valid];
    let prior_badge = pool.badge("ALT8");
    assert!(save_comparison(&dir, &mut pool, &names, &complete, || {
        bail!("failed to commit active profile")
    })
    .is_err());
    assert_eq!(pool.badge("ALT8"), prior_badge);
    assert_eq!(read(&file), prior);
    assert_eq!(fs::read(dir.join("pool.json")).unwrap(), before);
    save_comparison(&dir, &mut pool, &names, &complete, || Ok(())).unwrap();
    assert_eq!(read(&file).lines().count(), 2);
    assert_ne!(fs::read(dir.join("pool.json")).unwrap(), before);
    for lane in 2..6 {
        let mut retry = [complete[1].clone(), complete[1].clone()];
        retry[0][lane][0] = -1;
        save_comparison(&dir, &mut pool, &names, &retry, || Ok(())).unwrap();
        assert!(pool.contains("ALT8"));
        assert!(!pool.contains("ALT"));
    }
    let restored = [complete[1].clone(), complete[1].clone()];
    save_comparison(&dir, &mut pool, &names, &restored, || Ok(())).unwrap();
    assert!(!pool.contains("ALT8"));
    for file in ["pool.json", "comparison.txt"] {
        fs::remove_file(dir.join(file)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
