//! Only the login check waits for a new network interface. Load the saved
//! profile first so that applications opening their first socket can use it.
use super::*;

// The saved profile already exhausted its launch retries. Running it again
// in this recovery batch could abort all other tests before the first result.
pub(super) fn alternatives(mut profiles: Vec<String>, failed: &str) -> Result<Vec<String>> {
    profiles.retain(|name| name != failed);
    ensure!(
        !profiles.is_empty(),
        "Профиль не запустился · нет других профилей"
    );
    Ok(profiles)
}

// A high latency is a reason for monitoring, but it does not mean that
// the user's working profile must be replaced while Windows is starting.
fn failed_services(sample: &Series) -> Result<u8> {
    let mut mask = 0;
    for (i, values) in sample[..6].iter().enumerate() {
        ensure!(
            values.len() == if i < 3 { 5 } else { 1 },
            "неполный замер подключения"
        );
        ensure!(
            values.iter().all(|&v| (-1..=PROBE_LIMIT).contains(&v)),
            "повреждён замер подключения"
        );
        if values.contains(&-1) {
            mask |= 1 << i;
        }
    }
    Ok(mask)
}

// None authorizes a search only after two failures of the same service.
// Cancellation, infrastructure errors and absence of a connection stay errors.
pub(super) fn verify(
    mut measure: impl FnMut(i32) -> Result<Series>,
    pause: impl FnOnce() -> Result<()>,
    connected: impl FnOnce() -> Result<bool>,
) -> Result<Option<Series>> {
    let first = measure(4)?;
    let faults = failed_services(&first)?;
    if faults == 0 {
        return Ok(Some(first));
    }
    pause()?;
    let second = measure(51)?;
    let confirmed = failed_services(&second)?;
    if confirmed == 0 {
        return Ok(Some(second));
    }
    ensure!(
        faults & confirmed != 0,
        "Сбой не повторился, но есть другие ошибки · текущий профиль сохранён"
    );
    ensure!(connected()?, "Сеть недоступна · профиль сохранён");
    Ok(None)
}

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
    fn sample() -> Series {
        let mut row = Series::default();
        for (i, lane) in row[..6].iter_mut().enumerate() {
            *lane = vec![900; if i < 3 { 5 } else { 1 }];
        }
        row
    }
    fn with_reading(service: usize, value: i32) -> Result<Series> {
        let mut row = sample();
        *row.get_mut(service)
            .and_then(|v| v.first_mut())
            .context("missing service")? = value;
        Ok(row)
    }
    #[test]
    fn startup_recovery_excludes_only_the_failed_profile() -> Result<()> {
        let failed = "general (ALT1)";
        let names = ["general (ALT11)", failed, "general"].map(String::from);
        assert_eq!(
            alternatives(names.to_vec(), failed)?,
            ["general (ALT11)", "general"]
        );
        assert!(alternatives(vec![failed.into()], failed).is_err());
        Ok(())
    }
    #[test]
    fn working_login_does_not_repeat_or_search_even_if_slow() -> Result<()> {
        let actual = verify(|_| Ok(sample()), || panic!("delay"), || panic!("online"))?;
        assert_eq!(actual, Some(sample()));
        Ok(())
    }
    #[test]
    fn every_required_service_must_fail_twice_and_network_must_be_available() -> Result<()> {
        for service in 0..6 {
            let failed = with_reading(service, -1)?;
            let recovered = verify(
                |base| Ok(if base == 4 { failed.clone() } else { sample() }),
                || Ok(()),
                || panic!("already recovered"),
            )?;
            assert_eq!(recovered, Some(sample()));
            let measure = |_| Ok(failed.clone());
            assert!(verify(measure, || Ok(()), || Ok(true))?.is_none());
            assert!(verify(measure, || Ok(()), || Ok(false)).is_err());
            let changed = with_reading((service + 1) % 6, -1)?;
            assert!(verify(
                |base| Ok(if base == 4 {
                    failed.clone()
                } else {
                    changed.clone()
                }),
                || Ok(()),
                || panic!("unrelated failures")
            )
            .is_err());
        }
        Ok(())
    }
    #[test]
    fn incomplete_or_cancelled_login_cannot_trigger_search() -> Result<()> {
        assert!(verify(|_| Ok(Series::default()), || panic!(), || panic!()).is_err());
        for invalid in [-2, PROBE_LIMIT + 1] {
            assert!(verify(|_| with_reading(1, invalid), || panic!(), || panic!()).is_err());
        }
        let failed = with_reading(1, -1)?;
        let Err(error) = verify(
            |_| Ok(failed.clone()),
            || Err(cancel::Cancelled.into()),
            || panic!("cancelled"),
        ) else {
            bail!("ignored cancellation")
        };
        assert!(error.is::<cancel::Cancelled>());
        Ok(())
    }
    #[test]
    fn ready_link_has_no_sleep_or_network_warning() -> Result<()> {
        await_link(|| true, |_| panic!("unexpected delay"), || panic!("ready"))
    }
    #[test]
    fn slow_or_missing_link_has_one_warning_and_a_bounded_wait() -> Result<()> {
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
            )?;
            assert_eq!((waits, warnings), (expected, 1));
        }
        Ok(())
    }
    #[test]
    fn cancellation_interrupts_network_wait() -> Result<()> {
        let mut waits = 0;
        let Err(err) = await_link(
            || false,
            |_| {
                waits += 1;
                Err(cancel::Cancelled.into())
            },
            || {},
        ) else {
            bail!("ignored cancellation")
        };
        assert!(err.is::<cancel::Cancelled>());
        assert_eq!(waits, 1);
        Ok(())
    }
}
