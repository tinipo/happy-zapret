use super::*;

// Retry only reads. No process may be stopped or launched on an incomplete snapshot.
pub(super) fn stable_snapshot<T>(mut read: impl FnMut() -> Result<T>) -> Result<T> {
    for delay in [15, 35, 75, 120] {
        match read() {
            Ok(value) => return Ok(value),
            Err(_) => thread::sleep(ms(delay)),
        }
    }
    read()
}

// After a cancelled job Windows can briefly still list a terminating child.
// Wait for absence or an exact, owned identity. Never adopt a new PID.
fn after_cleanup(
    guard: &Guard,
    mut current: impl FnMut() -> Result<Option<(u32, String)>>,
) -> Result<Option<(u32, String)>> {
    for delay in [0, 30, 60, 120, 240] {
        if delay != 0 {
            thread::sleep(ms(delay));
        }
        let result = current().and_then(|v| {
            if let Some((_, id)) = &v {
                guard.check(Some(id))?;
            }
            Ok(v)
        });
        if result.is_ok() || delay == 240 {
            return result;
        }
    }
    unreachable!()
}

// None = outside an operation. A guarded job may only touch its initial
// instance or a process whose creation time it recorded during this job.
#[derive(Clone, Default)]
pub(super) struct Guard {
    pub expected: Option<String>,
    pub touched: bool,
}
impl Guard {
    pub fn check(&self, current: Option<&str>) -> Result<()> {
        ensure!(self.expected.as_deref() == current, "профиль изменён извне");
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn cancelled_launch_waits_for_stale_snapshot_but_never_adopts_another_process() -> Result<()> {
    let g = Guard {
        expected: None,
        touched: true,
    };
    let mut tries = 0;
    let v = after_cleanup(&g, || {
        tries += 1;
        match tries {
            1 => bail!("image query failed"),
            2 => Ok(Some((22, "stale".into()))),
            _ => Ok(None),
        }
    })?;
    assert!(v.is_none());
    assert_eq!(tries, 3);
    assert!(after_cleanup(&g, || Ok(Some((22, "foreign".into())))).is_err());
    let mut attempts = 0;
    let n = stable_snapshot(|| {
        attempts += 1;
        if attempts == 1 {
            bail!("process exited")
        }
        Ok(42)
    })?;
    assert_eq!(n, 42);
    assert!(stable_snapshot::<()>(|| bail!("access denied")).is_err());
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restore {
    Untouched,
    Stopped,
    Restart(bool),
}

fn plan(guard: &Guard, current: Option<&str>, original: Option<bool>) -> Result<Restore> {
    if !guard.touched {
        return Ok(Restore::Untouched);
    }
    if current.is_some() {
        guard.check(current)?
    }
    Ok(original.map_or(Restore::Stopped, Restore::Restart))
}

struct Snapshot {
    profile: Profile,
    running: Option<bool>,
}
impl Snapshot {
    fn rollback(
        self,
        state: &mut Profile,
        guard: &Guard,
        current: Option<(u32, String)>,
        stop: impl FnOnce(&Profile, u32, &str) -> Result<()>,
        restart: impl FnOnce(&mut Profile, bool) -> Result<()>,
    ) -> Result<()> {
        let action = plan(
            guard,
            current.as_ref().map(|(_, id)| id.as_str()),
            self.running,
        )?;
        if action == Restore::Untouched {
            *state = self.profile;
            return Ok(());
        }
        if let Some((pid, id)) = current {
            ensure!(
                state.owned == pid,
                "активный процесс принадлежит другой операции"
            );
            stop(state, pid, &id)?;
        }
        report(
            99,
            if self.running.is_some() {
                "Восстанавливаю предыдущий профиль"
            } else {
                "Восстанавливаю остановленное состояние"
            },
            "",
        );
        *state = self.profile;
        state.owned = 0;
        if let Restore::Restart(managed) = action {
            restart(state, managed)?
        }
        Ok(())
    }
}

impl Profile {
    pub(super) fn transaction(
        &mut self,
        work: impl FnOnce(&mut Profile) -> Result<()>,
    ) -> Result<()> {
        cancelled()?;
        let initial = active(&self.root)?;
        self.transaction_from(initial, work)
    }

    fn transaction_from(
        &mut self,
        initial: Option<u32>,
        work: impl FnOnce(&mut Profile) -> Result<()>,
    ) -> Result<()> {
        ensure!(self.guard.is_none(), "Уже выполняется смена профиля");
        let prior = Snapshot {
            profile: self.clone(),
            running: initial.map(isolate::managed),
        };
        self.guard = Some(Guard {
            expected: initial.map(isolate::identity).transpose()?,
            touched: false,
        });
        // An unwinding failure on the coordinator must take the same rollback
        // path as a failed probe, including identity checks before any stop.
        let result = cancel::worker(|| work(self));
        let guard = self
            .guard
            .take()
            .context("Утрачено состояние смены профиля")?;
        let Err(error) = result else { return Ok(()) };
        let cancel = error.is::<cancel::Cancelled>();
        if cancel {
            report(98, "Завершаю запущенные процессы", "")
        }
        let recovery = (|| -> Result<()> {
            let current = if guard.touched {
                after_cleanup(&guard, || {
                    active(&self.root)?
                        .map(|pid| isolate::identity(pid).map(|id| (pid, id)))
                        .transpose()
                })?
            } else {
                None
            };
            prior.rollback(
                self,
                &guard,
                current,
                |p, pid, id| terminate_known(pid, &p.root.join(r"bin\winws2.exe"), Some(id)),
                |p, managed| {
                    p.launch_profile(&p.alt.clone(), managed)?;
                    ensure!(
                        active(&p.root)? == Some(p.owned),
                        "восстановленный профиль завершился"
                    );
                    Ok(())
                },
            )
        })();

        if let Err(e) = recovery {
            bail!("{error:#} · ошибка восстановления: {e:#}")
        }
        if cancel {
            bail!("Подбор отменён")
        }
        Err(error)
    }

    pub(super) fn activate_staged(&mut self, next: Profile) -> Result<()> {
        self.transaction(move |p| {
            p.stop()?;
            p.root = next.root;
            p.alt = next.alt;
            p.owned = 0;
            cancelled()?;
            p.start(&p.alt.clone())?;
            // check() saves active.txt only after successful verification.
            p.check()
        })
    }
}

// Back up the two related history files only when a validated scan is ready.
// active.txt is the last atomic write; no prior configuration is published
// while candidates are still being checked.
pub(super) fn commit_history(dir: &Path, write: impl FnOnce() -> Result<()>) -> Result<()> {
    let mut before = vec![];
    for name in ["comparison.txt", "pool.json"] {
        let file = dir.join(name);
        let bytes = match fs::read(&file) {
            Ok(data) => Some(data),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        before.push((file, bytes));
    }
    let Err(e) = cancel::worker(write) else {
        return Ok(());
    };
    let mut failures = vec![];
    for (file, bytes) in before {
        let restored = match bytes {
            Some(original) if fs::read(&file).ok().as_ref() != Some(&original) => {
                atomic(file, original)
            }
            None if file.exists() => fs::remove_file(file).map_err(Into::into),
            _ => Ok(()),
        };
        if let Err(err) = restored {
            failures.push(err.to_string())
        }
    }
    ensure!(
        failures.is_empty(),
        "{e:#} · ошибка восстановления истории: {}",
        failures.join(", ")
    );
    Err(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coordinator_panic_restores_both_files_and_untouched_profile() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-rollback-{}", stamp()));
        fs::create_dir(&dir)?;
        let comparison = dir.join("comparison.txt");
        let pool = dir.join("pool.json");
        fs::write(&comparison, b"saved\r\n")?;
        let mut state = Profile {
            root: dir.clone(),
            alt: "before".into(),
            ..Profile::default()
        };
        // No process snapshot or process control. The synthetic guard remains
        // untouched and the history writes are restricted to the test folder.
        for fail_during_write in [true, false] {
            let result = state.transaction_from(None, |p| {
                p.alt = "changed".into();
                if !fail_during_write {
                    panic!("simulated coordinator panic");
                }
                commit_history(&dir, || {
                    atomic(comparison.clone(), "changed")?;
                    atomic(pool.clone(), "new")?;
                    panic!("simulated commit panic");
                })
            });
            assert!(result.is_err());
            assert!(state.guard.is_none());
            assert_eq!(state.alt, "before");
            assert_eq!(fs::read(&comparison)?, b"saved\r\n");
            assert!(!pool.exists());
        }
        fs::remove_file(comparison)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
    #[test]
    fn nested_transaction_cannot_replace_the_active_guard() -> Result<()> {
        let mut state = Profile::default();
        state.transaction_from(None, |p| {
            assert!(p.transaction_from(None, |_| Ok(())).is_err());
            assert!(p.guard.is_some());
            Ok(())
        })?;
        assert!(state.guard.is_none());
        Ok(())
    }

    #[test]
    fn windows_job_cancel_during_start_then_restore() -> Result<()> {
        // Use stdin-bound Windows child processes only. No driver, saved task or connection.
        fn spawn() -> Result<startup::Launch> {
            startup::Launch::spawn(
                hidden(sys("cmd.exe"))
                    .args(["/d", "/q", "/c", "set /p hz_wait="])
                    .stdin(std::process::Stdio::piped()),
            )
        }
        let other = spawn()?;
        let other_id = isolate::identity(other.child.id())?;
        let mut trials = 0;
        for delay in [0, 5, 20, 60, 130, 245, 350] {
            for was_running in [false, true] {
                for _ in 0..2 {
                    let mut candidate = spawn()?;
                    let pid = candidate.child.id();
                    candidate.check(pid)?;
                    let handle = Handle(unsafe { OpenProcess(0x100000, 0, pid) });
                    ensure!(!handle.0.is_null());
                    thread::sleep(ms(delay));
                    let token = cancel::USER.child();
                    token.stop();
                    assert!(candidate
                        .wait(Some(&token), ms(500))
                        .unwrap_err()
                        .is::<cancel::Cancelled>());
                    drop(candidate);
                    let guard = Guard {
                        expected: None,
                        touched: true,
                    };
                    let current = after_cleanup(&guard, || {
                        if unsafe { WaitForSingleObject(handle.0, 0) } == WAIT_OBJECT_0 {
                            return Ok(None);
                        }
                        Ok(Some((pid, isolate::identity(pid)?)))
                    })?;
                    assert!(current.is_none());
                    let snapshot = Snapshot {
                        profile: Profile {
                            alt: "original".into(),
                            ..Default::default()
                        },
                        running: was_running.then_some(true),
                    };
                    let mut state = Profile {
                        alt: "candidate".into(),
                        ..Default::default()
                    };
                    let mut restored = None;
                    snapshot.rollback(
                        &mut state,
                        &guard,
                        current,
                        |_, _, _| panic!("no live candidate remains"),
                        |saved, managed| {
                            assert!(managed);
                            assert_eq!(saved.alt, "original");
                            let child = spawn()?;
                            child.check(child.child.id())?;
                            restored = Some(child);
                            Ok(())
                        },
                    )?;
                    assert_eq!(state.alt, "original");
                    assert_eq!(restored.is_some(), was_running);
                    assert_eq!(isolate::identity(other.child.id())?, other_id);
                    trials += 1;
                }
            }
        }
        assert_eq!(trials, 28);
        Ok(())
    }
    #[test]
    fn stopped_never_restarts_and_foreign_instance_is_untouched() {
        let mut guard = Guard {
            expected: Some("12-start".into()),
            touched: true,
        };
        for current in [None, Some("12-start")] {
            assert_eq!(plan(&guard, current, None).unwrap(), Restore::Stopped);
            for managed in [false, true] {
                assert_eq!(
                    plan(&guard, current, Some(managed)).unwrap(),
                    Restore::Restart(managed)
                )
            }
        }
        assert!(plan(&guard, Some("12-reused"), Some(true)).is_err());
        guard.touched = false;
        assert_eq!(plan(&guard, None, Some(true)).unwrap(), Restore::Untouched);
    }
    #[test]
    fn failed_import_restores_root_name_and_launch_mode_in_order() -> Result<()> {
        for running in [None, Some(true), Some(false)] {
            let backup = Snapshot {
                profile: Profile {
                    root: "old".into(),
                    alt: "general (ALT3)".into(),
                    ..Profile::default()
                },
                running,
            };
            let mut work = Profile {
                root: "staged".into(),
                alt: "general (ALT5)".into(),
                owned: 42,
                guard: None,
            };
            let guard = Guard {
                expected: Some("42-start".into()),
                touched: true,
            };
            let stopped = std::cell::Cell::new(false);
            let mut launched = None;
            backup.rollback(
                &mut work,
                &guard,
                Some((42, "42-start".into())),
                |p, pid, id| {
                    assert_eq!(
                        (p.root.as_path(), pid, id),
                        (Path::new("staged"), 42, "42-start")
                    );
                    stopped.set(true);
                    Ok(())
                },
                |p, managed| {
                    assert!(stopped.get());
                    assert_eq!(p.root, Path::new("old"));
                    assert_eq!(p.alt, "general (ALT3)");
                    assert!(p.guard.is_none());
                    launched = Some(managed);
                    Ok(())
                },
            )?;
            assert!(stopped.get());
            assert_eq!(work.root, Path::new("old"));
            assert_eq!(work.alt, "general (ALT3)");
            assert_eq!(work.owned, 0);
            assert_eq!(launched, running);
        }
        Ok(())
    }
    #[test]
    fn foreign_pid_or_failed_stop_never_launches_another_copy() {
        for (pid, id) in [(42, "42-other-start"), (57, "42-start"), (42, "42-start")] {
            let backup = Snapshot {
                profile: Profile::default(),
                running: Some(true),
            };
            let mut work = Profile {
                owned: 42,
                ..Profile::default()
            };
            let guard = Guard {
                expected: Some("42-start".into()),
                touched: true,
            };
            let mut attempts = 0;
            let r = backup.rollback(
                &mut work,
                &guard,
                Some((pid, id.into())),
                |_, _, _| {
                    attempts += 1;
                    bail!("stop failed")
                },
                |_, _| panic!("restarted before cleanup"),
            );
            assert!(r.is_err());
            assert_eq!(attempts, usize::from(pid == 42 && id == "42-start"));
        }
    }
    #[test]
    fn cancellation_between_history_and_active_commit_preserves_both_files() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-cancel-{}", stamp()));
        fs::create_dir(&dir)?;
        for name in ["pool.json", "comparison.txt"] {
            fs::write(dir.join(name), name)?;
        }
        let result = commit_history(&dir, || {
            atomic(dir.join("pool.json"), "new tickets")?;
            atomic(dir.join("comparison.txt"), "new comparison")?;
            Err(cancel::Cancelled.into())
        });
        assert!(result.unwrap_err().is::<cancel::Cancelled>());
        for name in ["pool.json", "comparison.txt"] {
            assert_eq!(read(dir.join(name)), name);
            fs::remove_file(dir.join(name))?;
        }
        fs::remove_dir(dir)?;
        Ok(())
    }
    #[test]
    fn failed_commit_restores_original_bytes_and_absence() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-history-{}", stamp()));
        fs::create_dir(&dir)?;
        let file = dir.join("comparison.txt");
        fs::write(&file, b"old\r\n")?;
        let pool = dir.join("pool.json");
        let err = commit_history(&dir, || {
            atomic(file.clone(), "replacement")?;
            atomic(pool.clone(), "changed")?;
            bail!("active.txt locked")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "active.txt locked");
        assert_eq!(fs::read(&file)?, b"old\r\n");
        assert!(!pool.exists());
        fs::remove_file(file)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
