use super::*;
use std::sync::{mpsc, Barrier};

fn sample(n: usize, yt: i32, discord: i32, cf: i32) -> Series {
    let mut s = Series::default();
    s[0] = vec![yt; n];
    s[1] = vec![discord; n];
    s[2] = vec![cf; n];
    s
}
fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("general (ALT{i})")).collect()
}

#[test]
fn failed_youtube_does_not_authorize_slow_or_unstable_replacement() {
    let mut old = sample(5, 650, 100, 50);
    old[0][1] = -1;
    let slow = sample(5, 3200, 100, 50);
    assert!(!better(&old, &slow));
    assert!(!compromise(&old, &slow));
    assert!(better(&old, &sample(5, 520, 100, 50)));
    let marginal = sample(5, 521, 100, 50);
    assert!(!better(&old, &marginal));
    assert!(compromise(&old, &marginal));
    for (service, spike) in [(0, 3200), (1, 950), (2, 1200), (3, -1), (4, -1)] {
        let mut candidate = sample(5, 300, 100, 50);
        if service < 3 {
            candidate[service][2] = spike
        } else {
            candidate[service].push(spike)
        }
        assert!(!better(&old, &candidate), "service {service}");
    }
}
#[test]
fn replacements_preserve_other_services_and_require_fresh_complete_samples() {
    for n in [3, 5] {
        let mut old = sample(n, 900, 100, 50);
        old[1][0] = -1;
        for (discord, cf) in [(151, 50), (100, 101), (100, 201), (600, 50), (100, -1)] {
            assert!(!better(&old, &sample(n, 200, discord, cf)));
        }
        let good = sample(n, 200, 150, 100);
        assert!(better(&old, &good));
        for i in 0..3 {
            let mut short = good.clone();
            short[i].pop();
            assert!(!better(&old, &short));
        }
        assert!(!better(&good, &good));
        assert!(!better(&Series::default(), &good));
        assert!(!better(&old, &Series::default()));
        assert!(better(&sample(n, -1, -1, -1), &good));
        assert!(!better(&sample(n, -1, -1, -1), &sample(n, 700, 10, 10)));
        assert!(!better(
            &sample(n, 600, 300, 200),
            &sample(n, 480, 300, 200)
        ));
        assert!(better(&sample(n, 600, 300, 200), &sample(n, 470, 300, 200)));
    }
}
#[test]
fn same_tail_at_all_stages_and_single_cloudflare_penalty() {
    for n in [3, 5, 10] {
        let mut s = sample(n, 100, 100, 100);
        assert_eq!(quality(&s), 93);
        s[0][0] = 2000;
        assert_eq!((score(&s), quality(&s)), (875, 85));
    }
    let mut alt=parse("ALT7|10|414,381,434,426,492,409,414,395,374,386|428,412,380,349,493,391,377,372,339,382|91,76,74,75,75,352,76,77,85,79");
    assert_eq!((delta(&alt[2], true), score(&alt)), (65, 1187));
    alt[2][5] = 76;
    assert_eq!((delta(&alt[2], true), score(&alt)), (4, 1004));
}
#[test]
fn close_final_rechecks_in_reverse_order_and_keeps_failures() -> Result<()> {
    let mut rows = [
        sample(10, 120, 100, 100),
        sample(10, 100, 100, 100),
        sample(10, 122, 100, 100),
    ];
    for s in &mut rows {
        s[3] = vec![55]
    }
    let mut calls = vec![];
    repeat_close(&[2, 0, 1], &mut rows, |i, _| {
        calls.push(i);
        let mut s = sample(10, 90, 100, 100);
        if i == 1 {
            s[0][7] = -1
        }
        s[3] = vec![60];
        Ok(s)
    })?;
    assert_eq!(calls, [0, 1]);
    assert_eq!(rows[0][3], [55, 60]);
    assert_eq!(score(&rows[1]), -1);
    assert_eq!(rows[2][0].len(), 10);
    assert_eq!(rows[0][0].len(), 20);
    assert!(score(&rows[0]) < score(&rows[2]));
    let saved = comparison(&names(3), &rows)?;
    for (line, s) in saved.lines().zip(&rows) {
        assert_eq!(&parse(line), s)
    }
    Ok(())
}
#[test]
fn repeat_never_runs_on_wide_gap_or_lone_finalist_and_propagates_errors() {
    let mut rows = [
        sample(10, 121, 100, 100),
        sample(10, 100, 100, 100),
        sample(10, -1, 100, 100),
    ];
    for list in [vec![0, 1, 2], vec![0, 2], vec![]] {
        repeat_close(&list, &mut rows, |_, _| panic!("unexpected repeat")).unwrap();
    }
    rows[0] = rows[1].clone();
    assert!(repeat_close(&[0, 1], &mut rows, |_, _| Ok(sample(9, 1, 1, 1))).is_err());
    let e = repeat_close(&[0, 1], &mut rows, |_, _| Err(cancel::Cancelled.into())).unwrap_err();
    assert!(e.is::<cancel::Cancelled>());
}
#[test]
fn broken_history_cannot_become_a_winner() {
    for s in [
        "ALT|10|1|1|1",
        "ALT|1|200,1|1|1",
        "ALT|1|x,1|1|1",
        "ALT|21|1|1|1",
        "ALT|1|1|-2|1",
        "ALT|1|1|1|60001",
    ] {
        assert_eq!(score(&parse(s)), -1);
    }
    let list = names(3);
    let valid = row(&list[2], &sample(20, 300, 200, 50));
    assert_eq!(
        shortlist(
            &list,
            &list[0],
            &format!("ALT1|3|10,10,10|20,20,20|1,1,1\n{valid}")
        )[1],
        list[2]
    );
}
#[test]
fn saved_schedule_handles_bad_cache_ties_and_missing_profiles() -> Result<()> {
    let dir = env::temp_dir().join(format!("hz-times-{}", stamp()));
    fs::create_dir(&dir)?;
    let path = dir.join("probe-times.json");
    let list = names(5);
    fs::write(&path, "{")?;
    let mut times = queue::Timings::load(&dir);
    assert_eq!(times.order(&list, &[]), [0, 1, 2, 3, 4]);
    times.save(&dir, &list, &[30, 50, 50, u64::MAX, 0])?;
    times.save(&dir, &list, &[0, 0, 0, 0, 40])?;
    let times = queue::Timings::load(&dir);
    assert_eq!(times.order(&list, &[]), [3, 1, 2, 4, 0]);
    assert_eq!(times.order(&list, &list[..1]), [0, 3, 1, 2, 4]);
    fs::remove_file(path)?;
    fs::remove_dir(dir)?;
    Ok(())
}
#[test]
fn invalid_queue_fails_before_any_launch() {
    for (width, order) in [
        (0, vec![0, 1]),
        (3, vec![0, 1]),
        (2, vec![1, 1]),
        (2, vec![0, 2]),
        (2, vec![0]),
    ] {
        assert!(queue::run(
            &names(2),
            width,
            &order,
            |_, _, _, _| panic!(),
            |_, _, _, _| panic!(),
            |_, _| panic!()
        )
        .is_err())
    }
}
#[test]
fn publisher_can_wait_for_next_job_without_blocking_scheduler() -> Result<()> {
    let (send, recv) = mpsc::channel();
    let mut published = vec![];
    let result = queue::run(
        &names(3),
        1,
        &[2, 1, 0],
        |i, _, _, _| {
            if i == 1 {
                send.send(())?
            }
            Ok(sample(3, 100 + i as i32, 200, 50))
        },
        |_, _, _, _| Ok(None),
        |n, i| {
            if n == 1 {
                recv.recv_timeout(ms(2000)).unwrap()
            }
            published.push(i)
        },
    )?;
    assert_eq!(published, [2, 1, 0]);
    assert_eq!(result.samples[2][0], [102; 3]);
    Ok(())
}
#[test]
fn watch_confirms_without_batch_barrier_and_stops_siblings() -> Result<()> {
    let barrier = Barrier::new(2);
    let mut lanes = vec![];
    let result = queue::run(
        &names(4),
        2,
        &[0, 1, 2, 3],
        |i, _, _, token| {
            assert!(i < 2);
            barrier.wait();
            if i == 0 {
                token.wait(ms(3000))?;
                bail!("sibling did not stop")
            }
            Ok(sample(3, 100, 200, 50))
        },
        |i, _, _, _| {
            assert_eq!(i, 1);
            Ok(Some(sample(5, 800, 100, 50)))
        },
        |_, i| lanes.push(i),
    )?;
    assert_eq!(result.found.unwrap().0, 1);
    assert!(lanes.is_empty());
    assert_eq!(result.elapsed[0], 0);
    cancel::USER.check()
}
#[test]
fn mixed_width_stress_exactly_once_and_stable_order() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let list = names(23);
    for pass in 0..60 {
        let width = [1, 2, 4][pass % 3];
        let mut order: Vec<_> = (0..list.len()).rev().collect();
        order.rotate_left(pass % list.len());
        let calls: Vec<_> = list.iter().map(|_| AtomicUsize::new(0)).collect();
        let mut published = vec![];
        let result = queue::run(
            &list,
            width,
            &order,
            |i, lane, _, _| {
                assert!(lane.index() < width);
                if (i + pass) % 3 == 0 {
                    thread::yield_now()
                }
                assert_eq!(calls[i].fetch_add(1, Ordering::Relaxed), 0);
                Ok(sample(3, (100 + i) as i32, 90, 50))
            },
            |_, _, _, _| Ok(None),
            |n, i| {
                assert_eq!(n, published.len() + 1);
                published.push(i)
            },
        )?;
        published.sort_unstable();
        assert_eq!(published, (0..list.len()).collect::<Vec<_>>());
        for (i, s) in result.samples.iter().enumerate() {
            assert_eq!(s[0][0], 100 + i as i32)
        }
    }
    Ok(())
}
#[test]
fn concurrent_confirmations_yield_one_result_and_no_more_work() -> Result<()> {
    for width in [2, 4] {
        let gate = Barrier::new(width);
        let jobs = names(width + 1);
        let batch = queue::run(
            &jobs,
            width,
            &(0..jobs.len()).collect::<Vec<_>>(),
            |i, _, _, _| {
                assert!(i < width);
                Ok(sample(3, 200, 100, 50))
            },
            |i, _, _, _| {
                gate.wait();
                Ok(Some(sample(5, 700 + i as i32, 100, 50)))
            },
            |_, _| panic!("published after confirmation"),
        )?;
        let (i, previous) = batch.found.unwrap();
        assert_eq!(previous[0][0], 700 + i as i32);
        assert_eq!(batch.elapsed.iter().filter(|&&ms| ms > 0).count(), 1);
    }
    Ok(())
}
#[test]
fn failed_confirmation_releases_lane_for_next_candidate() -> Result<()> {
    let result = queue::run(
        &names(3),
        1,
        &[1, 2, 0],
        |i, lane, _, _| {
            assert_eq!(lane.index(), 0);
            assert_ne!(i, 0);
            Ok(sample(3, 200, 100, 50))
        },
        |i, _, _, _| Ok((i == 2).then(|| sample(5, 900, 100, 50))),
        |_, _| {},
    )?;
    assert_eq!(result.found.unwrap().0, 2);
    assert_eq!(result.elapsed[0], 0);
    Ok(())
}
