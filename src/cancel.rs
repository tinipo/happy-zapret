//! The UI and the elevated worker share the same cancellation marker.
//! A local stop also lets a queue retire its remaining lanes without cancelling
//! the parent operation (e.g. once a replacement has passed confirmation).
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub static USER: LazyLock<Token<'static>> = LazyLock::new(|| {
    #[cfg(test)]
    let marker = LAB_STATE.get().map(|dir| dir.join("cancel"));
    #[cfg(not(test))]
    let marker = Some(home().join("cancel"));
    Token::new(marker)
});

#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Подбор отменён")
    }
}
impl std::error::Error for Cancelled {}

pub struct Token<'a> {
    marker: Option<P>,
    parent: Option<&'a Token<'a>>,
    stopped: AtomicBool,
}
impl Token<'_> {
    pub fn new(marker: Option<P>) -> Self {
        Self {
            marker,
            parent: None,
            stopped: AtomicBool::new(false),
        }
    }
    pub fn child(&self) -> Token<'_> {
        Token {
            marker: None,
            parent: Some(self),
            stopped: AtomicBool::new(false),
        }
    }
    pub fn stop(&self) -> bool {
        !self.stopped.swap(true, Ordering::AcqRel)
    }
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.parent.is_some_and(Token::stopped)
    }
    pub fn check(&self) -> Result<()> {
        if self.stopped.load(Ordering::Acquire) || self.marker.as_ref().is_some_and(|p| p.exists())
        {
            return Err(Cancelled.into());
        }
        if let Some(parent) = self.parent {
            return parent.check();
        }
        Ok(())
    }
    pub fn wait(&self, delay: Duration) -> Result<()> {
        let start = Instant::now();
        loop {
            self.check()?;
            let left = delay.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(());
            }
            thread::sleep(left.min(ms(40)));
        }
    }
    // Drop the future on cancellation, including DNS, TLS and response body reads.
    pub fn run<T>(&self, future: impl std::future::Future<Output = Result<T>>) -> Result<T> {
        route::runtime()?.block_on(async {
            let mut work = std::pin::pin!(future);
            loop {
                self.check()?;
                if let Ok(result) = tokio::time::timeout(ms(40), work.as_mut()).await {
                    self.check()?;
                    return result;
                }
            }
        })
    }
}
pub fn begin() -> Result<()> {
    let marker = home().join("cancel");
    if !marker.try_exists()? {
        return Ok(());
    }
    reset_marker(&marker, &job_gate::name(&sid()?))
}

pub(super) fn reset_marker(marker: &Path, gate: &str) -> Result<()> {
    job_gate::dispatch(gate, || {
        job_gate::exclusive(gate, 0, || match fs::remove_file(marker) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).context("Не удалось сбросить отмену"),
        })
    })
}
// A panicking probe must follow the same cancellation and cleanup path as an
// ordinary worker failure, including when a second worker also fails.
pub fn worker<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("ошибка потока проверки")))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parent_stops_nested_workers_but_not_siblings() -> Result<()> {
        let parent = USER.child();
        let child = parent.child();
        let pair = child.child();
        let sibling = parent.child();
        assert!(child.stop());
        assert!(pair.stopped());
        assert!(pair.check().unwrap_err().is::<Cancelled>());
        sibling.check()?;
        assert!(parent.stop());
        assert!(sibling.check().unwrap_err().is::<Cancelled>());
        USER.check()
    }
    #[test]
    fn cancellation_drops_pending_request_and_local_stop_is_scoped() {
        let token = USER.child();
        let dropped = AtomicBool::new(false);
        struct Mark<'a>(&'a AtomicBool);
        impl Drop for Mark<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release)
            }
        }
        let (ready, rx) = std::sync::mpsc::channel();
        thread::scope(|s| {
            let task = s.spawn(|| {
                token.run(async {
                    let _guard = Mark(&dropped);
                    ready.send(()).unwrap();
                    std::future::pending::<Result<()>>().await
                })
            });
            rx.recv_timeout(ms(2000)).unwrap();
            let start = Instant::now();
            token.stop();
            assert!(task.join().unwrap().unwrap_err().is::<Cancelled>());
            assert!(start.elapsed() < ms(1000));
        });
        assert!(dropped.load(Ordering::Acquire));
        USER.check().unwrap();
    }
    #[test]
    fn marker_interrupts_wait_outside_fixed_task() {
        let path = env::temp_dir().join(format!("hz-{}-cancel", stamp()));
        let t = Token::new(Some(path.clone()));
        let child = t.child();
        t.check().unwrap();
        fs::write(&path, "1").unwrap();
        assert!(child.wait(ms(1000)).unwrap_err().is::<Cancelled>());
        assert!(t.check().is_err());
        fs::remove_file(path).unwrap();
        t.check().unwrap()
    }
}
