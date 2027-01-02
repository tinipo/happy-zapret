use super::*;
use std::sync::{mpsc, Barrier};

fn sample(n: usize, yt: i32, discord: i32, cf: i32) -> Series {
    let mut s = Series::default();
    s[0] = vec![yt; n];
    s[1] = vec![discord; n];
    s[2] = vec![cf; n];
    for lane in &mut s[3..6] {
        lane.push(180);
    }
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
            candidate[service][0] = spike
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
        let mut s = sample(3, 90, 100, 100);
        if i == 1 {
            s[0][2] = -1
        }
        s[3] = vec![60];
        Ok(s)
    })?;
    assert_eq!(calls, [0, 1]);
    assert_eq!(rows[0][3], [55, 60]);
    assert_eq!(score(&rows[1]), -1);
    assert_eq!(rows[2][0].len(), 10);
    assert_eq!(rows[0][0].len(), 13);
    assert!(score(&rows[0]) < score(&rows[2]));
    let saved = comparison(&names(3), &rows)?;
    for (line, s) in saved.lines().zip(&rows) {
        assert_eq!(&parse(line), s)
    }
    Ok(())
}

#[test]
fn parallel_final_preserves_preliminary_ties_and_repeats_in_reverse() -> Result<()> {
    for width in [2, 4] {
        let names = names(5);
        let mut rows: Vec<_> = [130, 180, 160, 120, 140]
            .into_iter()
            .map(|yt| sample(3, yt, 110, 60))
            .collect();
        let top = parallel_final(
            &names,
            &mut rows,
            width,
            |name, _, token| {
                token.check()?;
                assert!([3, 0, 4].into_iter().any(|i| names[i] == name));
                Ok(complete(10))
            },
            |_, total| assert_eq!(total, 3),
        )?;
        assert_eq!(top, [3, 0, 4]);
        let mut order = vec![];
        let winner = finish_contest(&mut rows, false, Some(top), |i, n, _| {
            order.push((i, n));
            Ok(complete(n))
        })?;
        assert_eq!(winner, 3);
        assert_eq!(order, [(0, 3), (3, 3)]);
        assert_eq!(
            rows.iter().map(|s| s[0].len()).collect::<Vec<_>>(),
            [13, 3, 3, 13, 10]
        );
    }
    Ok(())
}

#[test]
fn failed_batch_never_publishes_partial_finalists() {
    for truncated in [true, false] {
        let mut rows = vec![complete(3); 4];
        let before = rows.clone();
        let result = parallel_final(
            &names(4),
            &mut rows,
            2,
            |name, _, token| {
                token.check()?;
                if name == "general (ALT2)" {
                    if truncated {
                        return Ok(complete(3));
                    }
                    bail!("worker failed");
                }
                Ok(complete(10))
            },
            |_, _| {},
        );
        assert!(result.is_err());
        assert_eq!(rows, before);
    }
}

#[test]
fn parallel_all_eliminated_must_run_reserve() -> Result<()> {
    let mut rows = vec![complete(3); 5];
    let top = parallel_final(
        &names(5),
        &mut rows,
        4,
        |_, _, _| {
            let mut failed = complete(2);
            failed[5][0] = -1;
            Ok(failed)
        },
        |_, _| {},
    )?;
    assert!(top.is_empty());
    let winner = finish_contest(&mut rows, false, Some(top), |i, n, _| {
        assert_eq!((i, n), (3, 10));
        Ok(complete(n))
    })?;
    assert_eq!(winner, 3);
    Ok(())
}

#[test]
fn manual_switch_requires_all_six_checks_and_five_rounds() -> Result<()> {
    Verification::Manual.check(&complete(5))?;
    assert!(Verification::Manual.check(&complete(3)).is_err());
    for i in 0..6 {
        let mut short = complete(5);
        short[i].pop();
        assert!(Verification::Manual.check(&short).is_err());
        for v in [-1, PROBE_MS as i32 + 1] {
            let mut failed = complete(5);
            failed[i][0] = v;
            assert!(Verification::Manual.check(&failed).is_err());
        }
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
fn shortlist_prioritizes_healthy_complete_history_over_a_slow_final() {
    let list = names(4);
    let mut incomplete = complete(10);
    incomplete[5].clear();
    let table = [
        row(&list[1], &sample(10, 700, 140, 80)),
        row(&list[2], &complete(3)),
        row(&list[3], &incomplete),
    ]
    .join("\n");
    assert_eq!(
        shortlist(&list, &list[0], &table),
        [list[0].clone(), list[2].clone(), list[1].clone()]
    );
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
        "ALT|1|1|1|1|1|1|1|1|1|1|1|1|1|1",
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
    fs::write(dir.join(".managed"), "rust")?;
    let root = dir.join("zapret");
    fs::create_dir(&root)?;
    let legacy = root.join("probe-times.json");
    fs::write(&legacy, r#"{"ALT4":100}"#)?;
    let path = dir.join("probe-times.json");
    let list = names(5);
    let mut old = queue::Timings::load(&root);
    assert_eq!(old.order(&list, &[]), [4, 0, 1, 2, 3]);
    old.save(&list, &[50, 0, 0, 0, 0])?;
    assert_eq!(
        queue::Timings::load(&root).order(&list, &[]),
        [4, 0, 1, 2, 3]
    );
    fs::write(&path, "{")?;
    let mut times = queue::Timings::load(&root);
    assert_eq!(times.order(&list, &[]), [0, 1, 2, 3, 4]);
    times.save(&list, &[30, 50, 50, u64::MAX, 0])?;
    times.save(&list, &[0, 0, 0, 0, 40])?;
    let times = queue::Timings::load(&root);
    assert_eq!(times.order(&list, &[]), [3, 1, 2, 4, 0]);
    assert_eq!(times.order(&list, &list[..1]), [0, 3, 1, 2, 4]);
    assert_eq!(fs::read(&legacy)?, br#"{"ALT4":100}"#);
    fs::remove_file(legacy)?;
    fs::remove_dir(root)?;
    fs::remove_file(dir.join(".managed"))?;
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
            |_, _, _| panic!(),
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
        |i, _, _| {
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
        |i, _, token| {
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
            |i, lane, _| {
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
        let claims = std::sync::atomic::AtomicUsize::new(0);
        let batch = queue::run(
            &jobs,
            width,
            &(0..jobs.len()).collect::<Vec<_>>(),
            |i, _, _| {
                assert!(i < width);
                gate.wait();
                Ok(sample(3, 200, 100, 50))
            },
            |i, _, _, _| {
                assert_eq!(claims.fetch_add(1, std::sync::atomic::Ordering::Relaxed), 0);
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
        |i, lane, _| {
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

#[test]
fn ranking_is_stable_and_discards_failed_rechecks() {
    let mut samples = [
        sample(3, 100, 100, 50),
        sample(3, -1, 200, 50),
        sample(3, 100, 100, 50),
    ];
    assert_eq!(rank_candidates(&samples, [2, 1, 0]), [(2, 300), (0, 300)]);
    assert_eq!(close_pair(&[2, 1, 0], &samples), Some([2, 0]));
    samples[2][1][0] = -1;
    assert_eq!(rank_candidates(&samples, [2, 0]), [(0, 300)]);
    assert_eq!(close_pair(&[2, 0], &samples), None);
    assert!(rank_candidates(&samples, [1, 2]).is_empty());
}

fn complete(n: usize) -> Series {
    sample(n, 120, 110, 60)
}
#[test]
fn post_switch_is_not_a_score_only_decision() -> Result<()> {
    let reference = complete(10);
    let verify = Verification::Search(&reference);
    verify.check(&complete(3))?;
    let mut invalid = complete(10);
    invalid[3].clear();
    assert!(Verification::Search(&invalid).check(&complete(3)).is_err());
    let mut corrupt = complete(2);
    corrupt[4][0] = -2;
    assert!(check_attempt(&corrupt, 10).is_err());
    for i in 0..6 {
        for v in [-1, PROBE_MS as i32 + 1, 5500] {
            let mut s = complete(3);
            s[i][0] = v;
            if i >= 2 || v > 0 {
                assert!(score(&s) >= 0);
            }
            assert!(!ProfileStats::new(&s).qualified(3));
            let e = verify.check(&s).unwrap_err();
            assert!(e.to_string().contains(NAMES[i]));
        }
        let mut missing = complete(3);
        missing[i].clear();
        assert!(verify.check(&missing).is_err());
    }
    let mut slow = complete(3);
    slow[1].fill(900);
    assert!(verify.check(&slow).is_err());
    let mut ok = complete(3);
    ok[3][0] = PROBE_MS as i32;
    ok[7].push(-1);
    verify.check(&ok)?;
    Ok(())
}

#[test]
fn dropped_final_or_tiebreak_cannot_win_or_corrupt_history() -> Result<()> {
    for n in [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 13] {
        let mut broken = complete(n);
        broken[2][n - 1] = -1;
        let samples = [broken, complete(10)];
        assert_eq!(rank_candidates(&samples, 0..2)[0].0, 1);
        assert!(comparison(&names(2), &samples).is_ok());
    }
    assert!(comparison(&names(1), &[complete(4)]).is_err());
    let mut tied = [complete(10), complete(10), complete(10)];
    repeat_close(&[0, 1, 2], &mut tied, |_, _| {
        let mut s = complete(2);
        s[4][0] = -1;
        Ok(s)
    })?;
    assert_eq!(rank_candidates(&tied, 0..3), [(2, 350)]);
    assert_eq!(tied[0][0].len(), 12);
    Ok(())
}

#[test]
fn winner_keeps_its_identity_across_widths_and_skewed_completion() -> Result<()> {
    let list = names(24);
    let mut data = vec![complete(3); 24];
    for (i, s) in data.iter_mut().enumerate() {
        s[0].fill(100 + i as i32);
        if i < 9 {
            s[3 + i % 3][0] = -1;
        }
        if i == 9 {
            s[2][1] = -1;
        }
        if i == 10 {
            s[1][2] = PROBE_MS as i32 + 1;
        }
    }
    for pass in 0..40 {
        let mut order: Vec<_> = (0..24).rev().collect();
        order.rotate_right(pass % 24);
        for width in [1, 2, 4] {
            let batch = queue::run(
                &list,
                width,
                &order,
                |i, lane, _| {
                    if (i + lane.index() + pass) % 5 == 0 {
                        thread::yield_now();
                    }
                    Ok(data[i].clone())
                },
                |_, _, _, _| Ok(None),
                |_, _| {},
            )?;
            assert_eq!(batch.samples, data);
            let order = rank_candidates(&batch.samples, 0..24);
            assert_eq!(order.len(), 13);
            assert_eq!(order[0].0, 11);
        }
    }
    Ok(())
}
#[test]
fn a_concurrent_transport_failure_never_commits_partial_history() {
    for width in [2, 4] {
        let gate = Barrier::new(width);
        let before = Instant::now();
        let err = queue::run(
            &names(width),
            width,
            &(0..width).collect::<Vec<_>>(),
            |i, _, token| {
                gate.wait();
                if i == 0 {
                    bail!("no route")
                }
                token.wait(ms(3000))?;
                Ok(complete(3))
            },
            |_, _, _, _| panic!("confirmation after failure"),
            |_, _| panic!("partial result"),
        )
        .err()
        .unwrap();
        assert!(format!("{err:#}").contains("no route"));
        assert!(before.elapsed() < ms(1000));
    }
}

#[test]
#[ignore = "historical comparison files in HZ_TABLES, no network"]
fn replay_across_widths() -> Result<()> {
    let mut totals = [0usize; 5];
    for path in read(env::var("HZ_TABLES")?).lines() {
        let text = fs::read_to_string(path)?;
        let mut names = vec![];
        let mut samples = vec![];
        for line in text.lines() {
            let s = parse(line);
            if s[0].is_empty() {
                continue;
            }
            names.push(line.split('|').next().unwrap().to_string());
            samples.push(s);
        }
        if samples.is_empty() {
            continue;
        }
        totals[0] += 1;
        totals[1] += samples.len();
        let expected = rank_candidates(&samples, 0..samples.len());
        for s in &samples {
            let stats = ProfileStats::new(s);
            if stats.score >= 0 && !stats.critical_ok() {
                totals[2] += 1;
            }
            if stats.score >= 0 && s[..6].iter().flatten().any(|&v| v > PROBE_MS as i32) {
                totals[3] += 1;
            }
        }
        for width in [1, 2, 4] {
            let mut order = (0..names.len()).collect::<Vec<_>>();
            for pass in 0..3 {
                order.reverse();
                let len = names.len();
                order.rotate_right((width + pass) % len);
                let actual = queue::run(
                    &names,
                    width,
                    &order,
                    |i, _, _| {
                        if (i + pass) % 3 == 0 {
                            thread::yield_now();
                        }
                        Ok(samples[i].clone())
                    },
                    |_, _, _, _| Ok(None),
                    |_, _| {},
                )?;
                assert_eq!(actual.samples, samples);
                assert_eq!(rank_candidates(&actual.samples, 0..len), expected);
                totals[4] += 1;
            }
        }
    }
    println!(
        "files={} rows={} blocked_despite_score={} over{PROBE_MS}={} permutations={}",
        totals[0], totals[1], totals[2], totals[3], totals[4]
    );
    ensure!(totals[1] > 0);
    Ok(())
}

#[test]
fn panicking_worker_stops_waiting_siblings_without_poisoning_parent() -> Result<()> {
    for in_probe in [true, false] {
        let gate = Barrier::new(2);
        let start = Instant::now();
        let res = queue::run(
            &names(2),
            2,
            &[0, 1],
            |i, _, token| {
                gate.wait();
                if i == 0 {
                    let _ = token.wait(ms(3000));
                    bail!("secondary shutdown error")
                }
                assert!(!in_probe, "simulated probe panic");
                Ok(complete(3))
            },
            |_, _, _, _| panic!("simulated confirmation panic"),
            |_, _| panic!("unexpected progress"),
        );
        assert!(res
            .err()
            .unwrap()
            .to_string()
            .contains("ошибка потока проверки"));
        assert!(start.elapsed() < ms(1500));
        cancel::USER.check()?;
    }
    Ok(())
}
#[test]
fn confirmation_failure_serializes_stop_with_the_decision() -> Result<()> {
    let gate = Barrier::new(4);
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let res = queue::run(
        &names(4),
        4,
        &[0, 1, 2, 3],
        |_, _, _| {
            gate.wait();
            Ok(complete(3))
        },
        |_, _, _, _| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            bail!("first confirmation failed")
        },
        |_, _| panic!("unexpected progress"),
    );
    assert_eq!(res.err().unwrap().to_string(), "first confirmation failed");
    assert_eq!(calls.into_inner(), 1);
    cancel::USER.check()
}
#[test]
fn a_real_infrastructure_failure_beats_a_simultaneous_winner() {
    let gate = Barrier::new(2);
    let res = queue::run(
        &names(2),
        2,
        &[0, 1],
        |i, _, token| {
            gate.wait();
            if i == 0 {
                let _ = token.wait(ms(2000));
                bail!("transport lost")
            }
            Ok(complete(3))
        },
        |_, _, _, _| Ok(Some(complete(5))),
        |_, _| {},
    );
    let err = res.err().unwrap();
    assert!(format!("{err:#}").contains("transport lost"));
}

#[test]
#[ignore = "real HTTPS for queue workers sharing the current connection, no driver changes"]
fn live_shared_route() -> Result<()> {
    let p = Profile::load()?;
    let primary = active(&p.root)?.context("no active profile")?;
    let identity = isolate::identity(primary)?;
    for width in [1, 2, 4] {
        let start = Instant::now();
        let data = queue::run(
            &names(width),
            width,
            &(0..width).collect::<Vec<_>>(),
            |_, _, token| routed_with("current", ProbePlan::Reading(1), -1, 0, None, token),
            |_, _, _, _| Ok(None),
            |_, _| {},
        )?;
        ensure!(active(&p.root)? == Some(primary) && identity == isolate::identity(primary)?);
        for (i, s) in data.samples.iter().enumerate() {
            ensure!(s[..6]
                .iter()
                .all(|v| v.len() == 1 && (-1..=PROBE_MS as i32).contains(&v[0])));
            println!(
                "live width={width} slot={i} total={}ms qualified={} {}",
                start.elapsed().as_millis(),
                ProfileStats::new(s).qualified(1),
                row("current", s)
            );
        }
        thread::sleep(ms(1250));
    }
    Ok(())
}

#[test]
fn no_extra_finals_just_to_fill_vacancies() -> Result<()> {
    for failures in 0..=8 {
        let mut rows = vec![complete(3); 8];
        let mut count = 0;
        let winners = select_finalists(&mut rows, false, |i, _| {
            count += 1;
            let mut s = complete(10);
            if i < failures {
                s[1][2] = -1;
            }
            Ok(s)
        })?;
        let expected = (failures + 1).clamp(3, 8);
        assert_eq!(count, expected);
        assert_eq!(winners, (failures..expected).collect::<Vec<_>>());
    }
    let mut quick = vec![complete(3); 3];
    quick[0][5].clear();
    quick[1][2][2] = -1;
    assert_eq!(
        select_finalists(&mut quick, true, |_, _| panic!("quick repeated"))?,
        [2]
    );
    Ok(())
}

#[test]
fn failed_tiebreak_uses_only_as_many_reserves_as_needed() -> Result<()> {
    for survived in [true, false] {
        let mut rows = vec![complete(3); 6];
        let mut calls = Vec::new();
        let winner = choose_winner(&mut rows, false, |i, n, _| {
            calls.push((i, n));
            let mut s = complete(n);
            if (n == 3 && (i == 1 || !survived)) || matches!(i, 2 | 3) {
                s[4][0] = -1;
            }
            Ok(s)
        })?;
        assert_eq!(&calls[..5], &[(0, 10), (1, 10), (2, 10), (1, 3), (0, 3)]);
        if survived {
            assert_eq!(winner, 0);
            assert_eq!(calls.len(), 5);
        } else {
            assert_eq!(winner, 4);
            assert_eq!(&calls[5..], &[(3, 10), (4, 10)]);
            assert!(ProfileStats::new(&rows[4]).qualified(10));
        }
        assert!(comparison(&names(6), &rows).is_ok());
    }
    let mut quick = vec![complete(3); 3];
    assert_eq!(choose_winner(&mut quick, true, |_, _, _| panic!())?, 0);
    Ok(())
}

#[test]
fn failed_tiebreak_never_promotes_an_untested_or_interrupted_reserve() {
    for interrupted in [true, false] {
        let mut rows = vec![complete(3); 4];
        let error = choose_winner(&mut rows, false, |i, n, _| {
            if i == 3 && interrupted {
                return Err(cancel::Cancelled.into());
            }
            let mut s = complete(n);
            if n == 3 || i >= 2 {
                s[1][0] = -1;
            }
            Ok(s)
        })
        .unwrap_err();
        assert_eq!(error.is::<cancel::Cancelled>(), interrupted);
        if !interrupted {
            assert_eq!(error.to_string(), "нет подходящего профиля");
        }
    }
}

#[test]
fn repeated_outage_does_not_disqualify_every_working_alternative() -> Result<()> {
    for lane in 0..3 {
        let old = bench::failed_reading(lane);
        assert!(old[..3].iter().all(|v| v.len() == 3));
        for width in [1, 2, 4] {
            let jobs = names(12);
            let order = (0..12).rev().collect::<Vec<_>>();
            let probe = |i: usize, _: route::Lane, _: &cancel::Token| {
                let mut candidate = complete(3);
                candidate[0].fill(120 + i as i32);
                Ok(candidate)
            };
            let batch = queue::run(
                &jobs,
                width,
                &order,
                probe,
                |_, _, _, _| Ok(None),
                |_, _| {},
            )?;
            let eligible = batch.samples.iter().filter(|s| better(&old, s)).count();
            assert_eq!(eligible, 12);
            let mut now = complete(2);
            now[usize::from(lane == 2)].fill(-1);
            let short = queue::run(
                &jobs,
                width,
                &order,
                probe,
                |_, _, s, _| {
                    assert!(better(&old, s));
                    Ok(monitor::confirmed_baseline(
                        &old,
                        s,
                        now.clone(),
                        complete(2),
                    ))
                },
                |_, _| {},
            )?;
            let (winner, baseline) = short.found.unwrap();
            assert_eq!(baseline[0].len(), 5);
            assert!(better(&baseline, &complete(5)));
            println!("2.7.0: endpoint={lane} width={width} current=3 admitted={eligible}/12 confirmed={winner}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "real HTTPS through bound IPv4 worker sockets without launching a candidate"]
fn live_bound_transport() -> Result<()> {
    let p = Profile::load()?;
    let pid = active(&p.root)?.context("no primary profile")?;
    let id = isolate::identity(pid)?;
    ensure!(isolate::managed(pid), "primary must exclude worker ports");
    for width in [1, 2, 4] {
        let start = Instant::now();
        let data = queue::run(
            &names(width),
            width,
            &(0..width).collect::<Vec<_>>(),
            |_, lane, token| {
                let routed = route::Route::new(lane)?;
                let sample =
                    routed_with("bound", ProbePlan::Reading(1), -1, 0, Some(&routed), token)?;
                println!(
                    "bound width={width} lane={} {}ms {}",
                    lane.index(),
                    start.elapsed().as_millis(),
                    row("bound", &sample)
                );
                Ok(sample)
            },
            |_, _, _, _| Ok(None),
            |_, _| {},
        )?;
        ensure!(active(&p.root)? == Some(pid) && id == isolate::identity(pid)?);
        for s in &data.samples {
            ensure!(s[..6]
                .iter()
                .all(|v| v.len() == 1 && (-1..=PROBE_MS as i32).contains(&v[0])));
        }
        thread::sleep(ms(1200));
    }
    Ok(())
}
