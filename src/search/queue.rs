use super::*;
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

// Keys are installed profile names. Timing is only a scheduling hint: no
// admission, result order, shortlist or tie-breaking depends on this file.
pub(super) struct Timings {
    path: P,
    times: BTreeMap<String, u64>,
}
impl Timings {
    pub fn load(root: &Path) -> Self {
        // Keep per-build data beside the managed copy. Older builds stored it
        // inside zapret. Read that file once without replacing or deleting it.
        let dir = root
            .parent()
            .filter(|dir| dir.join(".managed").is_file())
            .map(Path::to_owned)
            .unwrap_or_else(vault);
        let path = dir.join("probe-times.json");
        let text = if path.exists() {
            read(&path)
        } else {
            read(root.join("probe-times.json"))
        };
        Self {
            path,
            times: serde_json::from_str(&text).unwrap_or_default(),
        }
    }
    pub fn order(&self, names: &[String], preferred: &[String]) -> Vec<usize> {
        let mut order: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let priority = preferred
                    .iter()
                    .position(|v| v == name)
                    .unwrap_or(usize::MAX);
                let delay = self
                    .times
                    .get(short(name))
                    .copied()
                    .unwrap_or(0)
                    .min(120_000);
                (priority, std::cmp::Reverse(delay), i)
            })
            .collect();
        order.sort_unstable();
        order.into_iter().map(|(_, _, i)| i).collect()
    }
    pub fn save(&mut self, names: &[String], elapsed: &[u64]) -> Result<()> {
        ensure!(names.len() == elapsed.len(), "неполные данные расписания");
        for (name, &time) in names.iter().zip(elapsed) {
            if time > 0 {
                self.times
                    .insert(short(name).to_string(), time.min(120_000));
            }
        }
        atomic(self.path.clone(), serde_json::to_vec(&self.times)?)
    }
}

pub(super) struct Batch {
    pub samples: Vec<Series>,
    pub elapsed: Vec<u64>,
    pub found: Option<(usize, Series)>,
}

// The caller drains the channel while the workers continue to acquire jobs.
// An atomic ticket reserves a single immutable (profile, output index) pair.
// A confirmation runs in the same lane as its probe, never on a borrowed lane.
pub(super) fn run(
    names: &[String],
    width: usize,
    order: &[usize],
    probe: impl Fn(usize, route::Lane, &cancel::Token) -> Result<Series> + Sync,
    confirm: impl Fn(usize, route::Lane, &Series, &cancel::Token) -> Result<Option<Series>> + Sync,
    mut progress: impl FnMut(usize, usize),
) -> Result<Batch> {
    ensure!(matches!(width, 1 | 2 | 4) && !names.is_empty());
    let mut check = order.to_vec();
    check.sort_unstable();
    ensure!(check.iter().copied().eq(0..names.len()), "неверная очередь");
    let mut result = Batch {
        samples: vec![Series::default(); names.len()],
        elapsed: vec![0; names.len()],
        found: None,
    };
    let jobs = AtomicUsize::new(0);
    // Serialise only the decision. Publish the stop before releasing the guard
    // so a simultaneous runner-up cannot start another set of live probes.
    let deciding = Mutex::new(());
    let token = cancel::USER.child();
    thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut handles = vec![];
        for slot in 0..width.min(names.len()) {
            let lane = route::Lane::new(slot, width)?;
            let (jobs, tx, token, probe, confirm) = (&jobs, tx.clone(), &token, &probe, &confirm);
            let deciding = &deciding;
            let worker = thread::Builder::new().spawn_scoped(scope, move || {
                let abort = |e: anyhow::Error| {
                    let first = token.stop();
                    if first || !e.is::<cancel::Cancelled>() {
                        let _ = tx.send(Err((first, e)));
                    }
                };
                let work = || -> Result<()> {
                    loop {
                        token.check()?;
                        let Some(&i) = order.get(jobs.fetch_add(1, Ordering::Relaxed)) else {
                            return Ok(());
                        };
                        token.check()?;
                        let started = Instant::now();
                        let name = names.get(i).context("неверный индекс профиля")?;
                        let sample =
                            probe(i, lane, token).with_context(|| short(name).to_owned())?;
                        let elapsed = u64::try_from(started.elapsed().as_millis().max(1))?;
                        token.check()?;
                        let decision = deciding
                            .lock()
                            .map_err(|_| anyhow::anyhow!("ошибка подтверждения"))?;
                        token.check()?;
                        let found = match cancel::worker(|| confirm(i, lane, &sample, token)) {
                            Ok(found) => found,
                            Err(e) => {
                                // Stop before releasing the decision lock, including
                                // on a panic. No runner-up may begin confirmation.
                                abort(e);
                                return Ok(());
                            }
                        };
                        let stop = found.is_some();
                        if stop && !token.stop() {
                            return Ok(());
                        }
                        drop(decision);
                        if tx.send(Ok((i, sample, elapsed, found))).is_err() || stop {
                            return Ok(());
                        }
                    }
                };
                if let Err(e) = cancel::worker(work) {
                    abort(e);
                }
            });
            handles.push(worker.inspect_err(|_| {
                token.stop();
            })?);
        }
        drop(tx);
        let mut count = 0usize;
        let mut failure = None;
        for message in rx {
            match message {
                Ok((i, sample, elapsed, found)) => {
                    let Some((output, duration)) =
                        result.samples.get_mut(i).zip(result.elapsed.get_mut(i))
                    else {
                        token.stop();
                        bail!("неверный индекс результата");
                    };
                    *output = sample;
                    *duration = elapsed;
                    count = count.checked_add(1).context("переполнение очереди")?;
                    if let Some(old) = found {
                        result.found.get_or_insert((i, old));
                    }
                    if !token.stopped() && cancelled().is_ok() {
                        if let Err(error) = cancel::worker(|| {
                            progress(count, i);
                            Ok(())
                        }) {
                            token.stop();
                            failure.get_or_insert(error);
                        }
                    }
                }
                Err((first, e)) => {
                    if first || failure.is_none() {
                        failure = Some(e);
                    }
                }
            }
        }
        for worker in handles {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("ошибка потока проверки"))?;
        }
        cancelled()?;
        if let Some(e) = failure {
            return Err(e);
        }
        ensure!(
            result.found.is_some() || count == names.len(),
            "неполный подбор"
        );
        Ok(())
    })?;
    Ok(result)
}

#[test]
fn failed_progress_stops_sibling_without_cancelling_parent() -> Result<()> {
    let both_ready = std::sync::Barrier::new(2);
    let interrupted = std::sync::atomic::AtomicBool::new(false);
    let result = run(
        &["a".into(), "b".into()],
        2,
        &[0, 1],
        |i, _, token| {
            both_ready.wait();
            if i == 1 {
                let wait = token.wait(ms(3000));
                interrupted.store(wait.is_err(), Ordering::Release);
                wait?;
            }
            Ok(Series::default())
        },
        |_, _, _, _| Ok(None),
        |_, _| panic!("progress"),
    );
    assert!(result.is_err());
    assert!(interrupted.load(Ordering::Acquire));
    cancel::USER.check()
}

#[test]
fn partial_schedule_never_overwrites_known_timings() {
    let mut hints = Timings {
        path: P::new(),
        times: BTreeMap::new(),
    };
    assert!(hints.save(&["a".into(), "b".into()], &[123]).is_err());
    assert!(hints.times.is_empty());
}
