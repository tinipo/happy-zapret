//! Opt-in Windows benchmark. Exercises the real worker queue and winner check.
use super::*;
use crate::scaling::measure_stage;

fn ready() -> Result<()> {
    ensure!(
        !Path::new("STOP").exists() && process_snapshot("cs2.exe", true)?.is_empty(),
        "stop requested or game running"
    );
    Ok(())
}

fn contest(
    p: &mut Profile,
    out: &mut fs::File,
    names: &[String],
    width: usize,
    cycle: usize,
) -> Result<()> {
    ready()?;
    let opt = Options::load(&p.root)?;
    let before = active(&p.root)?.context("missing original")?;
    ensure!(isolate::managed(before));
    let n = names.len();
    writeln!(out, "run;{cycle};{n};{width}")?;
    let order: Vec<_> = (0..n).collect();
    let mut batch = measure_stage(out, width, "main", |_| {
        queue::run(
            names,
            width,
            &order,
            |i, lane, token| opt.test_with(&p.root, &names[i], lane, 10, token),
            |_, _, _, _| Ok(None),
            |_, _| {},
        )
    })?;
    ensure!(active(&p.root)? == Some(before));
    for (i, s) in batch.samples.iter().enumerate() {
        writeln!(
            out,
            "candidate;{};{};{};{}",
            batch.elapsed[i],
            ProfileStats::new(s).qualified(10),
            score(s),
            row(&names[i], s)
        )?;
    }
    let finalists: Vec<_> = (0..n)
        .filter(|&i| ProfileStats::new(&batch.samples[i]).qualified(10))
        .collect();
    let repeat = Instant::now();
    repeat_close(&finalists, &mut batch.samples, |i, _| {
        let s = opt.test(&p.root, &names[i], route::Lane::new(0, 1)?, 3)?;
        writeln!(out, "extra;{}", row(&names[i], &s))?;
        Ok(s)
    })?;
    writeln!(out, "repeat;{}", repeat.elapsed().as_millis())?;
    let Some(&(i, cost)) = rank_candidates(&batch.samples, finalists).first() else {
        writeln!(out, "no-winner")?;
        return Ok(());
    };
    ready()?;
    ensure!(active(&p.root)? == Some(before));
    let winner = &names[i];
    let original = p.alt.clone();
    let t = Instant::now();
    let mut check = String::new();
    let verdict = p.transaction(|p| {
        let s = p.switch_verified(winner, &batch.samples[i])?;
        check = row(winner, &s);
        Ok(())
    });
    writeln!(
        out,
        "winner;{};{cost};{};{};{check};{verdict:?}",
        short(winner),
        t.elapsed().as_millis(),
        verdict.is_ok()
    )?;
    if p.alt != original {
        p.stop()?;
        p.start(&original)?;
    }
    let pid = active(&p.root)?.context("lost original")?;
    ensure!(isolate::managed(pid) && p.alt == original);
    Ok(())
}

#[test]
#[ignore = "dedicated empty directory, UAC, temporarily switches the live profile"]
fn live_finals() -> Result<()> {
    ensure!(unsafe { IsUserAnAdmin() } != 0);
    let mut out = fs::File::create_new("finals.log")?;
    let run = (|| -> Result<()> {
        let gate = Handle(unsafe {
            CreateMutexW(
                null(),
                0,
                w(format!(r"Local\HappyZapretJob-{}", sid()?)).as_ptr(),
            )
        });
        ensure!(
            matches!(unsafe { WaitForSingleObject(gate.0, 0) }, 0 | 128),
            "busy"
        );
        ready()?;
        let mut p = Profile::load()?;
        p.detect()?;
        let original = p.alt.clone();
        ensure!(short(&original) == read("requested-profile.txt").trim());
        p.owned = active(&p.root)?.context("no primary")?;
        ensure!(isolate::managed(p.owned));
        let installed = vault();
        let temp = env::current_dir()?.join("state");
        fs::create_dir(&temp)?;
        atomic(temp.join("isolated.pid"), isolate::identity(p.owned)?)?;
        LAB_STATE.set(temp).unwrap();
        let available = profiles(&p.root);
        let names = ["ALT9", "ALT5", "ALT12", "ALT11"].map(|v| format!("general ({v})"));
        ensure!(names.iter().all(|n| available.contains(n)));
        writeln!(
            out,
            "before;{};{};budget={PROBE_MS}",
            short(&original),
            p.owned
        )?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            for (cycle, order) in [[1, 2, 4], [2, 4, 1], [4, 1, 2]].into_iter().enumerate() {
                for width in order {
                    contest(&mut p, &mut out, &names[..3], width, cycle + 1)?;
                }
            }
            for width in [4, 2, 1] {
                contest(&mut p, &mut out, &names, width, 4)?;
            }
            Ok(())
        }));
        p.guard = None;
        if let Some(pid) = active(&p.root)? {
            ensure!(pid == p.owned, "external change");
            if p.alt != original {
                p.stop()?;
            }
        }
        if active(&p.root)?.is_none() {
            p.start(&original)?;
        }
        ensure!(active(&p.root)? == Some(p.owned) && isolate::managed(p.owned));
        atomic(installed.join("isolated.pid"), isolate::identity(p.owned)?)?;
        writeln!(out, "restored;{};{}", short(&p.alt), p.owned)?;
        let check = measure(&original, 5, -1, 0)?;
        writeln!(out, "control;{}", row(&original, &check))?;
        result.map_err(|_| anyhow::anyhow!("benchmark panic"))?
    })();
    writeln!(out, "end;{run:?}")?;
    run
}
