//! The UI and the elevated worker share the same cancellation marker.
//! A local stop also lets a queue retire its remaining lanes without cancelling
//! the parent operation (e.g. once a replacement has passed confirmation).
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub static USER: LazyLock<Token> =
    LazyLock::new(|| Token::new((!cfg!(test)).then(|| home().join("cancel"))));

#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Подбор отменён")
    }
}
impl std::error::Error for Cancelled {}

pub struct Token {
    marker: Option<P>,
    stopped: AtomicBool,
}
impl Token {
    pub fn new(marker: Option<P>) -> Self {
        Self {
            marker,
            stopped: AtomicBool::new(false),
        }
    }
    pub fn child(&self) -> Self {
        Self::new(self.marker.clone())
    }
    pub fn stop(&self) -> bool {
        !self.stopped.swap(true, Ordering::AcqRel)
    }
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<()> {
        if self.stopped() || self.marker.as_ref().is_some_and(|p| p.exists()) {
            return Err(Cancelled.into());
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
        self.check()?;
        route::RT.block_on(async {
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
    match fs::remove_file(home().join("cancel")) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).context("Не удалось сбросить отмену"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
