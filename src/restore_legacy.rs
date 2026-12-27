//! A preview window can be used with the already installed 2.5.2 task.
//! Only a failed rollback of an initially running managed instance qualifies.
use super::*;

fn failed_rollback(result: &str) -> bool {
    let mut lines = result.lines();
    lines.next() == Some("-1")
        && lines
            .next()
            .is_some_and(|s| s.contains("Подбор отменён") && s.contains("ошибка восстановления"))
}

pub(crate) fn dispatch_search(mode: &str, root: &Path) -> Result<()> {
    let snapshot = if matches!(mode, "scan" | "connected" | "quick") || profile_id(mode) {
        active(root)?
            .filter(|id| isolate::managed(*id))
            .map(|_| read(vault().join("active.txt")))
    } else {
        None
    };
    dispatch(mode)?;
    let Some(before) = snapshot.filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let result = read(vault().join("result.txt"));
    if !failed_rollback(&result) || !home().join("cancel").exists() {
        return Ok(());
    }
    log(
        home().join("watch.log"),
        &format!(
            "сбой отката · {}",
            result.lines().nth(1).unwrap_or_default()
        ),
    );
    // Let the scheduled task release its mutex. Refuse to touch an intervening operation.
    let task = running_task(&task("scan", &sid()?))?;
    for _ in 0..30 {
        thread::sleep(ms(50));
        if unsafe { task.State() }? != TASK_STATE_READY {
            continue;
        }
        if read(vault().join("result.txt")) != result
            || read(vault().join("active.txt")) != before
            || read(home().join("mode.txt")) != mode
            || !home().join("cancel").exists()
            || ui::pause_state() != 0
            || active(root)?.is_some()
        {
            return Ok(());
        }
        let profile = Profile::load()?;
        ensure!(same(root, &profile.root), "изменена папка zapret");
        // The existing resume operation is non-destructive. It will never stop another instance.
        cancel::begin()?;
        report(99, "Восстанавливаю предыдущий профиль", "");
        dispatch("resume")?;
        let running = active(root)?.context("не удалось восстановить профиль")?;
        let mut current = Profile::load()?;
        current.detect()?;
        ensure!(
            read(vault().join("result.txt")).lines().next() == Some("100")
                && current.alt == profile.alt
                && same(&current.root, root)
                && active(root)? == Some(running),
            "не удалось подтвердить восстановление профиля"
        );
        report(-1, "Подбор отменён · предыдущий профиль восстановлен", "");
        return Ok(());
    }
    Ok(())
}

#[test]
fn legacy_resume_requires_specific_terminal_failure() {
    assert!(failed_rollback("-1\nне запущен ALT4: Подбор отменён · ошибка восстановления: Запущена другая копия zapret\n"));
    for s in [
        "-1\nПодбор отменён",
        "99\nПодбор отменён · ошибка восстановления",
        "-1\nошибка восстановления",
        "100\nПодбор отменён · ошибка восстановления",
    ] {
        assert!(!failed_rollback(s));
    }
}
