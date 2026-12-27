//! Only the login check waits for a new network interface. Load the saved
//! profile first so that applications opening their first socket can use it.
use super::*;

pub(super) fn await_link(
    mut connected: impl FnMut() -> bool,
    mut wait: impl FnMut(Duration) -> Result<()>,
    waiting: impl FnOnce(),
) -> Result<()> {
    if connected() {
        return Ok(());
    }
    waiting();
    // Connectivity flags are hints. After the grace period the actual
    // service probes decide, as they do for a machine with an interface.
    for _ in 0..120 {
        wait(ms(250))?;
        if connected() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ready_link_has_no_sleep_or_network_warning() {
        await_link(|| true, |_| panic!("unexpected delay"), || panic!("ready")).unwrap();
    }
    #[test]
    fn slow_or_missing_link_has_one_warning_and_a_bounded_wait() {
        for (ready, expected) in [(1, 1), (12, 12), (121, 120)] {
            let (mut polls, mut waits, mut warnings) = (0, 0, 0);
            await_link(
                || {
                    polls += 1;
                    polls > ready
                },
                |d| {
                    assert_eq!(d, ms(250));
                    waits += 1;
                    Ok(())
                },
                || warnings += 1,
            )
            .unwrap();
            assert_eq!((waits, warnings), (expected, 1));
        }
    }
    #[test]
    fn cancellation_interrupts_network_wait() {
        let mut waits = 0;
        let err = await_link(
            || false,
            |_| {
                waits += 1;
                Err(cancel::Cancelled.into())
            },
            || {},
        )
        .unwrap_err();
        assert!(err.is::<cancel::Cancelled>());
        assert_eq!(waits, 1);
    }
}
