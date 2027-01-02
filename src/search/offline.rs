//! Opt-in benchmarks. No profile, service or public network dependency.
use super::*;
use std::hint::black_box;

fn median(mut t: Vec<u128>) -> u128 {
    t.sort_unstable();
    t[t.len() / 2]
}

#[test]
#[ignore = "synthetic timing benchmark, no live profiles"]
fn offline_benchmark() -> Result<()> {
    let names: Vec<_> = (0..15).map(|i| format!("ALT{i}")).collect();
    // Same deterministic data and per-finalist work in both schedulers.
    let series = |n: usize| -> Series {
        std::array::from_fn(|i| match i {
            0..=2 => vec![110; n],
            3..=5 => vec![110],
            _ => vec![],
        })
    };
    let timed = |n| {
        if n == 10 {
            thread::sleep(ms(40));
        }
        Ok(series(n))
    };
    let mut runs = [vec![], vec![], vec![]];
    for run in 0..5 {
        for step in 0..3 {
            let k = (run + step) % 3;
            let width = [1, 2, 4][k];
            let mut rows = vec![series(3); 3];
            let started = Instant::now();
            let top = if width == 1 {
                None
            } else {
                Some(parallel_final(
                    &names[..3],
                    &mut rows,
                    width,
                    |_, _, _| timed(10),
                    |_, _| {},
                )?)
            };
            let id = finish_contest(&mut rows, false, top, |_, n, _| timed(n))?;
            runs[k].push(started.elapsed().as_micros());
            assert_eq!(id, 0);
            assert_eq!(rows[0][0].len(), 13);
        }
    }
    for (width, times) in [1, 2, 4].into_iter().zip(runs) {
        println!("final x{width}, 5 runs, median us: {}", median(times));
    }
    if let Some(path) = env::var_os("HZ_LATEST_ROWS") {
        for line in fs::read_to_string(path)?.lines() {
            let mut s = parse(line);
            if s[0].len() < 10 {
                continue;
            }
            let name = line.split('|').next().unwrap();
            let last = ProfileStats::new(&s).score;
            for values in &mut s[..3] {
                values.truncate(10);
            }
            for values in &mut s[3..] {
                values.truncate(1);
            }
            println!(
                "replay {name} score 10={} last={last}",
                ProfileStats::new(&s).score
            );
        }
    }
    let test = parse("ALT|3|110,120,125|130,140,135|50,54,51");
    let probe = |i: usize, _: route::Lane, _: &cancel::Token| {
        thread::sleep(ms(if i == 14 { 105 } else { 12 }));
        Ok(test.clone())
    };
    let dir = env::temp_dir().join(format!("hz-bench-{}", stamp()));
    fs::create_dir(&dir)?;
    let fifo: Vec<_> = (0..names.len()).collect();
    fs::write(dir.join(".managed"), "rust")?;
    let root = dir.join("zapret");
    let mut times = queue::Timings::load(&root);
    let first = queue::run(&names, 2, &fifo, probe, |_, _, _, _| Ok(None), |_, _| {})?;
    times.save(&names, &first.elapsed)?;
    let learned = queue::Timings::load(&root).order(&names, &[]);
    fs::remove_file(dir.join(".managed"))?;
    fs::remove_file(dir.join("probe-times.json"))?;
    fs::remove_dir(dir)?;
    assert_eq!(learned[0], 14);
    for width in [1, 2, 4] {
        let mut results = [vec![], vec![]];
        for run in 0..5 {
            for j in [run % 2, 1 - run % 2] {
                let started = Instant::now();
                let result = queue::run(
                    &names,
                    width,
                    [&fifo, &learned][j],
                    probe,
                    |_, _, _, _| Ok(None),
                    |_, _| {},
                )?;
                assert_eq!(result.samples, first.samples);
                results[j].push(started.elapsed().as_millis());
            }
        }
        let [a, b] = results;
        println!(
            "queue x{width}, 5 runs, median ms: FIFO={} learned={}",
            median(a),
            median(b)
        );
    }
    let mut latency = vec![];
    let mut total = vec![];
    for _ in 0..5 {
        let start = Instant::now();
        let issued = Mutex::new(None);
        let (send, recv) = std::sync::mpsc::channel();
        let ready = Mutex::new(recv);
        let mut write = None;
        let gate = std::sync::Barrier::new(2);
        queue::run(
            &names[..3],
            2,
            &[0, 1, 2],
            |i, _, _| {
                if i < 2 {
                    gate.wait();
                }
                // The two workers may advance while the first write is stalled.
                // Measure when the third probe can run relative to that write.
                if i == 2 {
                    ready.lock().unwrap().recv_timeout(ms(2000))?;
                    *issued.lock().unwrap() = Some(Instant::now());
                }

                Ok(test.clone())
            },
            |_, _, _, _| Ok(None),
            |n, _| {
                if n == 1 {
                    write = Some(Instant::now());
                    send.send(()).unwrap();
                    thread::sleep(ms(250));
                }
            },
        )?;
        latency.push(
            issued
                .into_inner()
                .unwrap()
                .unwrap()
                .duration_since(write.unwrap())
                .as_micros(),
        );
        total.push(start.elapsed().as_millis());
    }
    println!(
        "progress 250ms x2, 5 runs: third job ready {} us after write began, queue drained {} ms",
        median(latency),
        median(total)
    );
    let mut watch = [vec![], vec![]];
    for run in 0..5 {
        for j in [run % 2, 1 - run % 2] {
            let time = Instant::now();
            let candidates = &names[..2];
            let work = |i: usize, _: route::Lane, token: &cancel::Token| {
                token.wait(ms(if i == 0 { 220 } else { 15 }))?;
                Ok(test.clone())
            };
            let confirm = |i: usize| {
                if i == 1 {
                    thread::sleep(ms(25));
                    Some(test.clone())
                } else {
                    None
                }
            };
            if j == 0 {
                let _all = queue::run(
                    candidates,
                    2,
                    &[0, 1],
                    work,
                    |_, _, _, _| Ok(None),
                    |_, _| {},
                )?;
                assert!(confirm(1).is_some());
            } else {
                let batch = queue::run(
                    candidates,
                    2,
                    &[0, 1],
                    work,
                    |i, _, _, _| Ok(confirm(i)),
                    |_, _| {},
                )?;
                assert_eq!(batch.found.unwrap().0, 1);
            }
            watch[j].push(time.elapsed().as_millis());
        }
    }
    let [a, b] = watch;
    println!(
        "watch x2, 5 runs, median ms: batch={} immediate including shutdown={}",
        median(a),
        median(b)
    );
    let mut cost = vec![];
    for _ in 0..5 {
        let t = Instant::now();
        for _ in 0..100_000 {
            black_box(score(black_box(&test)));
        }
        cost.push(t.elapsed().as_nanos() / 100_000);
    }
    println!(
        "score (3 series) median of 5x100000: {} ns/row",
        median(cost)
    );
    Ok(())
}

#[test]
#[ignore = "optional archive replay, set HZ_REPLAY to profiles.csv"]
fn offline_replay() -> Result<()> {
    let data = fs::read_to_string(env::var("HZ_REPLAY")?)?;
    let mut groups = std::collections::BTreeMap::new();
    let mut changed = 0;
    let mut total = 0;
    for line in data.lines().skip(1) {
        let f: Vec<_> = line.split(';').collect();
        ensure!(f.len() == 13, "missing columns");
        let s = parse(&format!("{}|{}|{}", f[3], f[4], f[12]));
        ensure!(!s[0].is_empty() && s[0].len() == f[4].parse::<usize>()?);
        let old = f[10].parse::<i32>()?;
        let new = score(&s);
        ensure!(
            (new < 0) == (old < 0),
            "unexpected change in mandatory checks"
        );
        changed += usize::from(old != new);
        total += 1;
        if s[0].len() == 10 && new >= 0 {
            groups
                .entry((f[0], f[1]))
                .or_insert_with(Vec::new)
                .push((new, f[3], f[11] == "да", s));
        }
    }
    ensure!(total > 0 && !groups.is_empty());
    println!("archive: {total} rows, {changed} scores changed, mandatory decisions unchanged");
    for ((run, width), mut group) in groups {
        group.sort_by_key(|r| r.0);
        let rows: Vec<_> = group.iter().map(|r| r.3.clone()).collect();
        let pair = close_pair(&(0..rows.len()).collect::<Vec<_>>(), &rows);
        let old = group.iter().find(|r| r.2).context("missing winner")?.1;
        println!(
            "run {run} x{width}, saved winner {old}, rescored finalists {:?}, repeat={}",
            group.iter().map(|r| (r.1, r.0)).collect::<Vec<_>>(),
            pair.is_some()
        );
    }
    Ok(())
}
