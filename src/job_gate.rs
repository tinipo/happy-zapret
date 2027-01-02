//! Serialize privileged jobs and keep their last status inside the same lock.
//! A contender never owns the result file, including on an error path.
use super::*;

pub(super) fn name(id: &str) -> String {
    format!(r"Local\HappyZapretJob-{id}")
}

// Keep a single client in charge of the shared request and reply for the
// entire dispatch. The elevated worker needs the independent job mutex,
// so the caller may hold that one only for the initial publication.
pub(super) fn dispatch<T>(job: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
    exclusive(&format!("{job}-dispatch"), 0, work)
}

struct Ownership(Handle);
impl Drop for Ownership {
    fn drop(&mut self) {
        let Self(handle) = self;
        // SAFETY: constructed only after a successful wait on this thread.
        unsafe {
            ReleaseMutex(handle.0);
        }
    }
}

pub(super) fn exclusive<T>(
    name: &str,
    wait_ms: u32,
    work: impl FnOnce() -> Result<T>,
) -> Result<T> {
    // SAFETY: the UTF-16 name lives through the call. Handle closes exactly once.
    let mutex = Handle(unsafe {
        CreateMutexExW(
            null(),
            w(name).as_ptr(),
            0,
            SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
        )
    });
    if mutex.0.is_null() {
        return Err(std::io::Error::last_os_error())
            .context("Не удалось проверить занятость приложения");
    }
    // SAFETY: mutex is non-null and remains live through the wait.
    match unsafe { WaitForSingleObject(mutex.0, wait_ms) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => {
            let _guard = Ownership(mutex);
            work()
        }
        WAIT_TIMEOUT => bail!("Уже идёт проверка"),
        _ => {
            Err(std::io::Error::last_os_error()).context("Не удалось дождаться завершения проверки")
        }
    }
}

#[test]
fn pending_dispatch_owns_mode_and_cancel_until_reply_but_allows_worker() -> Result<()> {
    let gate = name(&format!("dispatch-{}-{}", std::process::id(), stamp()));
    let dir = env::temp_dir().join(format!("hz-dispatch-{}", stamp()));
    fs::create_dir(&dir)?;
    let mode = dir.join("mode.txt");
    let cancel = dir.join("cancel");
    dispatch(&gate, || {
        exclusive(&gate, 0, || atomic(mode.clone(), "scan"))?;
        atomic(cancel.clone(), "stop")?;
        thread::scope(|scope| {
            scope
                .spawn(|| {
                    // This simulates the scheduling gap before the worker starts.
                    assert!(dispatch(&gate, || atomic(mode.clone(), "other")).is_err());
                    assert!(cancel::reset_marker(&cancel, &gate).is_err());
                    exclusive(&gate, 0, || {
                        assert_eq!(read(&mode), "scan");
                        assert_eq!(read(&cancel), "stop");
                        Ok(())
                    })
                })
                .join()
                .unwrap()
        })
    })?;
    cancel::reset_marker(&cancel, &gate)?;
    assert!(!cancel.try_exists()?);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn competing_job_cannot_reset_cancel_or_publish_status() -> Result<()> {
    let id = name(&format!("test-{}-{}", std::process::id(), stamp()));
    let dir = env::temp_dir().join(format!("hz-exclusive-{}", stamp()));
    fs::create_dir(&dir)?;
    let result = dir.join("result.txt");
    let marker = dir.join("cancel");
    let initial = "35\nпроверка";
    atomic(result.clone(), initial)?;
    atomic(marker.clone(), "1")?;
    let (begin, entered) = std::sync::mpsc::channel();
    let (release, finish) = std::sync::mpsc::channel();
    let holder = {
        let id = id.clone();
        let result = result.clone();
        thread::spawn(move || {
            exclusive(&id, 0, || {
                begin.send(())?;
                finish.recv_timeout(ms(5000))?;
                atomic(result, "100\nготово")
            })
        })
    };
    entered.recv_timeout(ms(5000))?;
    let refused = exclusive(&id, 0, || atomic(result.clone(), "-1\nзанято"));
    let reset = cancel::reset_marker(&marker, &id);
    let unchanged = read(&result) == initial && read(&marker) == "1";
    release.send(())?;
    holder.join().unwrap()?;
    assert!(refused.is_err() && reset.is_err() && unchanged);
    assert_eq!(read(&result), "100\nготово");
    cancel::reset_marker(&marker, &id)?;
    assert!(!marker.exists());
    fs::remove_dir_all(&dir)?;
    Ok(())
}
