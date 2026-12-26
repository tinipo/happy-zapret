use super::*;
use std::collections::BTreeMap;
use std::sync::mpsc;

// Keys are installed profile names. Timing is only a scheduling hint: no
// admission, result order, shortlist or tie-breaking depends on this file.
#[derive(Default)]
pub(super) struct Timings(BTreeMap<String, u64>);
impl Timings {
    pub fn load(dir: &Path) -> Self {
        Self(serde_json::from_str(&read(dir.join("probe-times.json"))).unwrap_or_default())
    }
    pub fn order(&self, names: &[String], preferred: &[String]) -> Vec<usize> {
        let mut order: Vec<_> = (0..names.len()).collect();
        order.sort_by_key(|&i| {
            let priority = preferred
                .iter()
                .position(|v| v == &names[i])
                .unwrap_or(usize::MAX);
            let delay = self
                .0
                .get(short(&names[i]))
                .copied()
                .unwrap_or(0)
                .min(120_000);
            (priority, std::cmp::Reverse(delay))
        });
        order
    }
    pub fn save(&mut self, dir: &Path, names: &[String], elapsed: &[u64]) -> Result<()> {
        for (name, &time) in names.iter().zip(elapsed) {
            if time > 0 {
                self.0.insert(short(name).to_string(), time.min(120_000));
            }
        }
        atomic(dir.join("probe-times.json"), serde_json::to_vec(&self.0)?)
    }
}

pub(super) struct Batch {
    pub samples: Vec<Series>,
    pub elapsed: Vec<u64>,
    pub found: Option<(usize, Series)>,
}

// The caller drains the channel while the workers continue to acquire jobs.
// Only the assignment cursor and the small rolling history share a lock.
// A confirmation runs in the same lane as its probe, never on a borrowed lane.
pub(super) fn run(
    names: &[String],
    width: usize,
    order: &[usize],
    probe: impl Fn(usize, route::Lane, u64, &cancel::Token) -> Result<Series> + Sync,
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
    let jobs = Mutex::new((0usize, Vec::<i32>::new()));
    let token = cancel::USER.child();
    thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut handles = vec![];
        for slot in 0..width.min(names.len()) {
            let lane = route::Lane::new(slot, width)?;
            let (jobs, tx, token, probe, confirm) = (&jobs, tx.clone(), &token, &probe, &confirm);
            handles.push(scope.spawn(move || {
                let work = || -> Result<()> {
                    loop {
                        token.check()?;
                        let (i, retry) = {
                            let mut q = jobs.lock().unwrap();
                            if q.0 == order.len() || token.stopped() {
                                return Ok(());
                            }
                            let i = order[q.0];
                            q.0 += 1;
                            (i, retry_budget(&q.1))
                        };
                        token.check()?;
                        let started = Instant::now();
                        let sample = probe(i, lane, retry, token)
                            .with_context(|| short(&names[i]).to_owned())?;
                        let elapsed = started.elapsed().as_millis().max(1) as u64;
                        token.check()?;
                        if score(&sample) >= 0 {
                            let latency = med(&sample[0]).max(med(&sample[1]));
                            jobs.lock().unwrap().1.push(latency);
                        }
                        let found = confirm(i, lane, &sample, token)?;
                        let stop = found.is_some();
                        if stop && !token.stop() {
                            return Ok(());
                        }
                        if tx.send(Ok((i, sample, elapsed, found))).is_err() || stop {
                            return Ok(());
                        }
                    }
                };
                if let Err(e) = work() {
                    if token.stop() {
                        let _ = tx.send(Err(e));
                    }
                }
            }))
        }
        drop(tx);
        let mut count = 0;
        let mut failure = None;
        for message in rx {
            match message {
                Ok((i, sample, elapsed, found)) => {
                    result.samples[i] = sample;
                    result.elapsed[i] = elapsed;
                    count += 1;
                    if let Some(old) = found {
                        result.found.get_or_insert((i, old));
                    }
                    if !token.stopped() && cancelled().is_ok() {
                        progress(count, i)
                    }
                }
                Err(e) => failure = Some(e),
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
