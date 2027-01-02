use super::*;

// A transient error on one endpoint followed by a different slow endpoint
// is not evidence that the first problem persisted.
pub(super) fn faults(s: &Series) -> u8 {
    let stats = ProfileStats::new(s);
    let mut mask = 0;
    for (i, values) in s[..6].iter().enumerate() {
        if values.iter().any(|&v| !(0..=PROBE_LIMIT).contains(&v)) {
            mask |= 1 << i;
        }
    }
    for (i, (lane, bound)) in stats.lanes.iter().zip([600, 600, 201]).enumerate() {
        if lane.median >= bound {
            mask |= 1 << i;
        }
    }
    mask
}

// Missing samples must not look like a healthy connection. Only -1 is
// a failed probe. Other out-of-range values indicate a damaged reading.
fn checked_faults(s: &Series, rounds: usize) -> Result<u8> {
    ensure!(
        rounds > 0
            && s[..6].iter().enumerate().all(|(i, v)| {
                v.len() == (if i < 3 { rounds } else { 1 })
                    && v.iter().all(|&value| (-1..=PROBE_LIMIT).contains(&value))
            }),
        "неполный или повреждённый замер мониторинга"
    );
    Ok(faults(s))
}

const OFFER_TTL_MS: u64 = 15 * 60 * 1000;

#[derive(Debug, PartialEq, Eq)]
struct Offer {
    text: String,
    written: SystemTime,
    name: String,
    faults: Option<u8>,
}

// A profile label alone cannot distinguish a new process, another round of
// measurements, or a later publication of the same candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OfferTicket {
    pub(crate) name: String,
    key: String,
}

impl OfferTicket {
    pub(crate) fn request(&self) -> String {
        format!("accept\n{}", self.key)
    }

    // LPARAM carries a short tag only until the receiving window can take
    // its own snapshot. The queue and the worker keep the full identity.
    pub(crate) fn signal(&self) -> isize {
        let digits = std::mem::size_of::<isize>().saturating_mul(2);
        self.key
            .get(..digits)
            .and_then(|s| usize::from_str_radix(s, 16).ok())
            .map_or(0, |tag| tag.max(1) as isize)
    }

    #[cfg(test)]
    pub(crate) fn preview(name: &str) -> Self {
        Offer {
            text: format!("preview\n{name}"),
            written: UNIX_EPOCH,
            name: name.into(),
            faults: None,
        }
        .ticket()
    }
}

const ALL_SERVICES: u8 = 0b11_1111;
const REQUEST_TTL_MS: u128 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WatchRequest<'a> {
    Accept(&'a str),
    Search {
        id: &'a str,
        mask: u8,
        width: usize,
        auto: bool,
        at: u128,
    },
}

fn monitor_request(cfg: Settings, id: &str, mask: u8, now: u128) -> String {
    format!("watch\n{id} {mask} {} {} {now}", cfg.width, cfg.auto as u8)
}

impl WatchRequest<'_> {
    fn validate(&self, cfg: Settings, process: &str, now: u128) -> Result<u8> {
        match *self {
            Self::Accept(_) => {
                ensure!(cfg.enabled && !cfg.auto, "режим мониторинга изменён");
                Ok(ALL_SERVICES)
            }
            Self::Search {
                id,
                mask,
                width,
                auto,
                at,
            } => {
                ensure!(
                    cfg.enabled
                        && width == cfg.width
                        && auto == cfg.auto
                        && id == process
                        && now.checked_sub(at).is_some_and(|age| age < REQUEST_TTL_MS),
                    "проверка устарела · профиль сохранён"
                );
                Ok(mask)
            }
        }
    }
}

fn valid_mask(value: &str) -> Option<u8> {
    value
        .parse()
        .ok()
        .filter(|v| (1..=ALL_SERVICES).contains(v))
}

// Keep the command and its binding in a single atomic mode.txt publication.
// In particular, never interpret a missing token as an automatic watch job.
pub(crate) fn worker_mode(request: &str) -> Result<(&str, Option<WatchRequest<'_>>)> {
    if let Some(key) = request.strip_prefix("accept\n") {
        ensure!(
            key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()),
            "неверное подтверждение замены"
        );
        return Ok(("accept", Some(WatchRequest::Accept(key))));
    }
    if let Some(fields) = request.strip_prefix("watch\n") {
        let mut fields = fields.split(' ');
        let msg = "неверный запрос мониторинга";
        let id = fields.next().context(msg)?;
        let mut numbers = id.split('-');
        ensure!(
            (0..3).all(|_| numbers.next().is_some_and(|v| v.parse::<u32>().is_ok()))
                && numbers.next().is_none(),
            msg
        );
        let mask = fields.next().and_then(valid_mask).context(msg)?;
        let width = fields
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&w| matches!(w, 1 | 2 | 4))
            .context(msg)?;
        let auto = match fields.next() {
            Some("1") => true,
            Some("0") => false,
            _ => bail!(msg),
        };
        let at = fields.next().and_then(|s| s.parse().ok()).context(msg)?;
        ensure!(fields.next().is_none(), msg);
        return Ok((
            "watch",
            Some(WatchRequest::Search {
                id,
                mask,
                width,
                auto,
                at,
            }),
        ));
    }
    ensure!(
        !matches!(request.split_whitespace().next(), Some("accept" | "watch")),
        "проверку нужно подтвердить заново"
    );
    Ok((request, None))
}

pub(crate) fn pending_ticket() -> Option<OfferTicket> {
    Some(offer_snapshot(&pending(), &expiration(), SystemTime::now())?.ticket())
}

fn expiration() -> P {
    home().join("offer-expired")
}

// Both reading paths require the complete two-round record, including the
// three auxiliary services. A damaged record must not become a legacy offer.
fn pair_row(line: &str) -> Option<(&str, Series)> {
    let name = line.split('|').next()?;
    let s = parse(line);
    (!name.is_empty()
        && row(name, &s) == line
        && s[0].len() == 2
        && s[3..6].iter().all(|v| v.len() == 1)
        && s[6..].iter().all(Vec::is_empty)
        && s.iter().flatten().all(|&v| (-1..=PROBE_LIMIT).contains(&v)))
    .then_some((name, s))
}

fn offer_snapshot(path: &Path, expired: &Path, now: SystemTime) -> Option<Offer> {
    use std::io::Read;
    // Both the timestamp and text must belong to the same atomic publication.
    let mut file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let written = metadata.modified().ok()?;
    if metadata.len() > 4096 || now.duration_since(written).ok()? >= ms(OFFER_TTL_MS) {
        return None;
    }
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let mut lines = text.lines();
    let owner = lines.next()?;
    let name = lines.next()?.to_owned();
    if owner.is_empty() || name.is_empty() {
        return None;
    }
    let symptoms = match lines.next() {
        None => None, // A legacy offer always needs a full verification.
        Some(width) => {
            if !matches!(width, "1" | "2" | "4") {
                return None;
            }
            lines.next()?.parse::<u128>().ok()?;
            let (current, old) = pair_row(lines.next()?)?;
            let (candidate, proposed) = pair_row(lines.next()?)?;
            let mask = match lines.next() {
                Some(saved) => valid_mask(saved)? & faults(&old),
                None => faults(&old),
            };
            let stats = ProfileStats::new(&proposed);
            if mask == 0
                || current == candidate
                || candidate != short(&name)
                || !stats.qualified(2)
                || stats.unhealthy()
                || lines.next().is_some()
            {
                return None;
            }
            Some(mask)
        }
    };
    let offer = Offer {
        text,
        written,
        name,
        faults: symptoms,
    };
    // Older builds stored a timestamp only. A refusal now retires this exact
    // publication even if a different offer is saved before the marker.
    match fs::File::open(expired) {
        Ok(file) => {
            let meta = file.metadata().ok()?;
            if meta.len() == 0 {
                if meta.modified().ok()? >= written {
                    return None;
                }
            } else {
                let mut key = String::new();
                file.take(65).read_to_string(&mut key).ok()?;
                if key.len() != 64
                    || !key.bytes().all(|b| b.is_ascii_hexdigit())
                    || key == offer.ticket().key
                {
                    return None;
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    Some(offer)
}

fn fresh_pending(id: &str, root: &Path, current: &str) -> Option<Offer> {
    let offer = offer_snapshot(&pending(), &expiration(), SystemTime::now())?;
    if !offer.belongs_to(id, current)
        || !profiles(root).contains(&offer.name)
        || !isolate::watchable(root, &offer.name)
    {
        return None;
    }
    Some(offer)
}

impl Offer {
    fn ticket(&self) -> OfferTicket {
        use sha2::{Digest, Sha256};
        let nanos = self
            .written
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let key = Sha256::new()
            .chain_update(nanos.to_le_bytes())
            .chain_update(self.text.as_bytes())
            .finalize();
        OfferTicket {
            name: short(&self.name).to_owned(),
            key: format!("{key:x}"),
        }
    }

    fn confirmed(self, key: &str) -> Result<Self> {
        ensure!(
            self.ticket().key == key,
            "предложение изменилось, подтвердите заново"
        );
        Ok(self)
    }

    fn relevant(&self, mask: u8) -> bool {
        mask != 0 && self.faults.is_none_or(|old| old & mask != 0)
    }

    fn belongs_to(&self, id: &str, current: &str) -> bool {
        self.name != current
            && self.text.lines().next() == Some(id)
            && self
                .text
                .lines()
                .nth(4)
                .is_none_or(|old| old.split('|').next() == Some(short(current)))
    }
}

// A manual check of the current profile is read-only. Keep an existing
// suggestion when the same problem persists, retire it on recovery.
pub(crate) fn review_offer(id: &str, sample: &Series) {
    if let Some(offer) = offer_snapshot(&pending(), &expiration(), SystemTime::now()) {
        if offer.text.lines().next() == Some(id) && !offer.relevant(faults(sample)) {
            let _ = fs::remove_file(pending());
        }
    }
}

// The tray has no write access to the elevated task's directory. Keep a
// local ticket so a recovered connection retires the old offer even if a
// later, unrelated failure is detected before its 15 minutes have elapsed.
pub(crate) fn expire_offer() -> Result<()> {
    retire_offer(false, None)
}

#[cfg(feature = "terminal")]
pub(crate) fn decline_offer(expected: &OfferTicket) -> Result<()> {
    retire_offer(true, Some(expected))
}

fn retire_offer(declined: bool, expected: Option<&OfferTicket>) -> Result<()> {
    let path = expiration();
    if let Some(offer) = offer_snapshot(&pending(), &path, SystemTime::now()) {
        ensure!(
            expected.is_none_or(|t| t == &offer.ticket()),
            "Предложение изменилось"
        );
        atomic(path, offer.ticket().key)?;
        if declined {
            if let (Some(id), Some(mask)) = (offer.text.lines().next(), offer.faults) {
                let cfg = Settings::load();
                if cfg.enabled && !cfg.auto {
                    atomic(
                        home().join("monitor-cooldown.txt"),
                        cooldown_key(cfg, id, mask),
                    )?;
                }
            }
        }
    }
    Ok(())
}

// A late timer must not dismiss a newer publication, even for the same PID.
fn retire_after_tick(offer: Option<&Offer>, id: &str) -> Result<()> {
    if let Some(offer) = offer.filter(|o| o.text.lines().next() == Some(id)) {
        retire_offer(false, Some(&offer.ticket()))?;
    }
    Ok(())
}

pub(crate) fn offer_for_ui(root: &Path) -> Option<OfferTicket> {
    let cfg = Settings::load();
    if !cfg.enabled || cfg.auto || !pending().is_file() {
        return None;
    }
    let mut profile = Profile::load().ok()?;
    if !same(&profile.root, root) {
        return None;
    }
    let pid = active(root).ok()??;
    let id = isolate::identity(pid).ok()?;
    profile.detect().ok()?;
    if !isolate::managed(pid) || isolate::identity(pid).ok()? != id {
        return None;
    }
    let offer = fresh_pending(&id, root, &profile.alt)?;
    Some(offer.ticket())
}

// Retain just the last independent confirmation, bound to this exact offer.
// The original two-line format remains valid for the five-round path.
const FAST_MS: u64 = 10_000;
fn recent_pair(
    text: &str,
    id: &str,
    a: &str,
    current: &str,
    width: usize,
    now: u128,
) -> Option<(Series, Series)> {
    let mut lines = text.lines();
    if lines.next()? != id || lines.next()? != a || lines.next()?.parse::<usize>().ok()? != width {
        return None;
    }
    let age = now.checked_sub(lines.next()?.parse().ok()?)?;
    if age > FAST_MS as u128 {
        return None;
    }
    let (active, old) = pair_row(lines.next()?)?;
    let (proposed, candidate) = pair_row(lines.next()?)?;
    if let Some(saved) = lines.next() {
        if valid_mask(saved)? & faults(&old) == 0 {
            return None;
        }
    }
    let stats = ProfileStats::new(&candidate);
    (active == short(current)
        && proposed == short(a)
        && active != proposed
        && lines.next().is_none()
        && ProfileStats::new(&old).unhealthy()
        && stats.qualified(2)
        && !stats.unhealthy())
    .then_some((old, candidate))
}

fn last_pair(s: &Series) -> Series {
    let mut tail = Series::default();
    for (i, (part, values)) in tail.iter_mut().zip(s).enumerate() {
        let keep = if i < 3 { 2 } else { 1 };
        part.extend(values.iter().skip(values.len().saturating_sub(keep)));
    }
    tail
}

fn accept_baseline(
    cached: Option<(Series, Series)>,
    current: Series,
    check: Series,
) -> Result<Option<Series>> {
    let n = if cached.is_some() { 3 } else { 5 };
    ensure!(
        current[..3].iter().all(|v| v.len() == n) && current[3..6].iter().all(|v| v.len() == 1),
        "неполный замер"
    );
    if faults(&last_pair(&current)) == 0 {
        return Ok(None);
    }
    let tail = last_pair(&check);
    let stats = ProfileStats::new(&tail);
    ensure!(
        stats.qualified(2) && !stats.unhealthy(),
        "кандидат не прошёл перепроверку"
    );
    let (current, check) = if let Some((old, previous)) = cached {
        // History cannot turn a recovered connection or a bad new sample into a switch.
        if !ProfileStats::new(&current).unhealthy() {
            return Ok(None);
        }
        ensure!(
            faults(&old) & faults(&current) != 0
                && ProfileStats::new(&check).qualified(3)
                && better(&current, &check),
            "кандидат не прошёл перепроверку"
        );
        (merge(&old, current), merge(&previous, check))
    } else {
        (current, check)
    };
    if !ProfileStats::new(&current).unhealthy() {
        return Ok(None);
    }
    ensure!(
        confirms(&current, &check),
        "кандидат не прошёл перепроверку"
    );
    Ok(Some(current))
}

fn cooldown_key(cfg: Settings, id: &str, mask: u8) -> String {
    format!("{id} {} {} {mask}", cfg.width, cfg.auto as u8)
}
fn cooling(path: &Path, key: &str) -> bool {
    read(path) == key
        && fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < ms(120000))
}

pub fn tick(publish: impl FnOnce(String)) -> Result<()> {
    support::game::poll();
    let cfg = Settings::load();
    if !cfg.enabled {
        support::event("пропуск · выключено в настройках");
        return Ok(());
    }
    cancelled()?;
    let mut p = Profile::load()?;
    let Some(pid) = active(&p.root)? else {
        support::event("пропуск · профиль остановлен");
        return Ok(());
    };
    let id = isolate::identity(pid)?;
    p.detect()?;
    let retry = home().join("monitor-cooldown.txt");
    let before = offer_snapshot(&pending(), &expiration(), SystemTime::now());
    let mut previous = 0;
    let mut s = measure(&p.alt, 1, -1, 0)?;
    for attempt in 0..2 {
        if attempt == 1 {
            s = retry_faults(&s, previous)?;
        }
        support::samples(
            if attempt == 0 {
                "мониторинг"
            } else {
                "повтор"
            },
            &p.alt,
            &s,
        );
        cancelled()?;
        if active(&p.root)? != Some(pid) || isolate::identity(pid)? != id || Settings::load() != cfg
        {
            support::event("пропуск · изменились настройки или процесс");
            return Ok(());
        }
        let mask = checked_faults(&s, 1)?;
        if mask != 0 && attempt == 0 {
            previous = mask;
            cancel::USER.wait(ms(650))?;
            continue;
        }
        let result = snapshot_from_stats(&p.alt, &ProfileStats::new(&s));
        if let Err(e) = atomic(home().join("monitor-result.txt"), &result) {
            log(home().join("watch.log"), &e.to_string());
        }
        publish(result);
        let confirmed = mask & previous;
        if confirmed == 0 {
            retire_after_tick(before.as_ref(), &id)?;
            let _ = fs::remove_file(retry);
            return Ok(());
        }
        // A validated HTTPS response already establishes connectivity.
        if !s[..3].iter().flatten().any(|&v| v >= 0) && !online() {
            cancelled()?;
            retire_after_tick(before.as_ref(), &id)?;
            support::event("поиск пропущен · нет сети");
            bail!("Сеть недоступна · профиль сохранён");
        }
        if !cfg.auto {
            if let Some(offer) = fresh_pending(&id, &p.root, &p.alt) {
                if offer.relevant(confirmed) {
                    support::event("ожидание подтверждения");
                    return Ok(());
                }
                retire_offer(false, Some(&offer.ticket()))?;
            }
        }
        let key = cooldown_key(cfg, &id, confirmed);
        if cooling(&retry, &key) {
            support::event("пропуск · недавний поиск без замены");
            return Ok(());
        }
        cancelled()?;
        if Settings::load() != cfg || active(&p.root)? != Some(pid) || isolate::identity(pid)? != id
        {
            return Ok(());
        }
        support::event("проблема подтверждена · поиск альтернатив");
        let request = monitor_request(cfg, &id, confirmed, stamp() / 1_000_000);
        let (status, result) = dispatch_result(&request)?;
        cancelled()?;
        ensure!(status == 100, "{result}");
        // Never delay an explicit hotkey, another process or another fault.
        if result == "лучшей замены нет" || result.starts_with("только вручную · ")
        {
            let _ = atomic(retry, key);
        }
        return Ok(());
    }
    unreachable!()
}

fn merge(first: &Series, rest: Series) -> Series {
    let mut all = first.clone();
    for (dst, src) in all.iter_mut().zip(rest) {
        dst.extend(src);
    }
    all
}

// Each pair is measured concurrently. Neither probe changes the primary.
// The manual path always probes both profiles again.
fn pair(
    parent: &cancel::Token,
    current: impl FnOnce(&cancel::Token) -> Result<Series> + Send,
    candidate: impl FnOnce(&cancel::Token) -> Result<Series>,
) -> Result<(Series, Series)> {
    fn side(
        token: &cancel::Token,
        read: impl FnOnce(&cancel::Token) -> Result<Series>,
    ) -> Result<Series> {
        cancel::worker(|| read(token)).inspect_err(|_| {
            token.stop();
        })
    }
    let token = parent.child();
    thread::scope(|scope| {
        let worker = thread::Builder::new().spawn_scoped(scope, || side(&token, current))?;
        let tested = side(&token, candidate);
        let old = worker
            .join()
            .map_err(|_| anyhow::anyhow!("ошибка потока мониторинга"))?;
        parent.check()?;
        match (old, tested) {
            (Ok(old), Ok(tested)) => Ok((old, tested)),
            (Err(e), Err(other)) if e.is::<cancel::Cancelled>() => Err(other),
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    })
}

fn confirms(old: &Series, candidate: &Series) -> bool {
    old[0].len() == 5 && ProfileStats::new(candidate).qualified(5) && better(old, candidate)
}

fn manual_pair(p: &Profile, opt: &Options, a: &str, n: usize) -> Result<(Series, Series)> {
    pair(
        &cancel::USER,
        |token| routed_with(&p.alt, ProbePlan::Reading(n), -1, 0, None, token),
        |token| opt.test_with(&p.root, a, route::Lane::new(0, 1)?, n, token),
    )
}

// The automatic notification deliberately leaves time to cancel. A fresh
// reading after that pause must still show the same fault on a live network.
fn still_needed(confirmed: u8, latest: &Series, online: impl FnOnce() -> bool) -> Result<bool> {
    if confirmed & checked_faults(latest, 1)? == 0 {
        return Ok(false);
    }
    ensure!(
        latest[..3]
            .iter()
            .flatten()
            .any(|&v| (0..=PROBE_LIMIT).contains(&v))
            || online(),
        "Сеть недоступна · профиль сохранён"
    );
    Ok(true)
}

// None continues looking. A healthy baseline stops every pending lane
// without authorizing a replacement, even if a candidate was faster.
pub(super) fn confirmed_baseline(
    old: &Series,
    sample: &Series,
    now: Series,
    extra: Series,
) -> Option<Series> {
    // Five readings can hide a recovery or a slowdown in the last two.
    // Check exactly the pair a later manual confirmation would reuse.
    let tail = last_pair(&now);
    if !ProfileStats::new(&tail).unhealthy() {
        return Some(tail);
    }
    if !ProfileStats::new(&now).unhealthy() {
        return Some(now);
    }
    // Two unrelated failures do not confirm a persistent problem. Do not let
    // the old samples outvote fresh readings of a different failed service.
    let recent = ProfileStats::new(&extra);
    if faults(old) & faults(&now) & faults(&tail) == 0 || !recent.qualified(2) || recent.unhealthy()
    {
        return None;
    }
    let current = if now[0].len() == 2 {
        merge(old, now)
    } else {
        now
    };
    if !ProfileStats::new(&current).unhealthy() || confirms(&current, &merge(sample, extra)) {
        Some(current)
    } else {
        None
    }
}

fn stopped_message(latest: u8) -> &'static str {
    if latest == 0 {
        "соединение восстановилось"
    } else {
        "сбой изменился · профиль сохранён"
    }
}

impl Profile {
    fn apply_alternative(
        &mut self,
        cfg: Settings,
        pid: u32,
        a: &str,
        current: &Series,
        offer: Option<&Offer>,
    ) -> Result<()> {
        cancelled()?;
        // Prepare the quiet launcher before disconnecting. Recheck the
        // authorization after preparation, immediately before the switch.
        let launch = isolate::watch_launcher(&self.root, a)?;
        ensure!(cfg.auto == offer.is_none(), "режим мониторинга изменён");
        if let Some(offer) = offer {
            ensure!(
                a == offer.name
                    && fresh_pending(&isolate::identity(pid)?, &self.root, &self.alt).as_ref()
                        == Some(offer),
                "предложение устарело"
            );
        }
        ensure!(
            Settings::load() == cfg && active(&self.root)? == Some(pid) && isolate::managed(pid),
            "профиль или настройки изменились"
        );
        self.stop()?;
        self.prepare_start(a)?;
        self.spawn_profile(&launch)?;
        drop(launch);
        let checked = self.verify_winner(a, Verification::Watch(current))?;
        ensure!(Settings::load() == cfg, "настройки изменены");
        self.complete(&checked, "замена выполнена")?;
        let _ = fs::remove_file(pending());
        Ok(())
    }

    #[cfg(test)]
    pub fn watch(&mut self, manual: bool) -> Result<()> {
        if manual {
            let ticket = pending_ticket().context("нет актуальной замены")?;
            self.watch_request(Some(WatchRequest::Accept(&ticket.key)))
        } else {
            let id = isolate::identity(active(&self.root)?.context("профиль остановлен")?)?;
            let request = monitor_request(Settings::load(), &id, ALL_SERVICES, stamp() / 1_000_000);
            self.watch_request(worker_mode(&request)?.1)
        }
    }

    pub(crate) fn watch_request(&mut self, expected: Option<WatchRequest<'_>>) -> Result<()> {
        let request = expected.context("нет подтверждения проверки")?;
        let manual = matches!(request, WatchRequest::Accept(_));
        let cfg = Settings::load();
        ensure!(
            cfg.enabled && !(manual && cfg.auto),
            "режим мониторинга изменён"
        );
        let pid = active(&self.root)?.context("профиль остановлен")?;
        ensure!(
            isolate::managed(pid),
            "перезапустите zapret через трей для изоляции"
        );
        let id = isolate::identity(pid)?;
        let trigger = request.validate(cfg, &id, stamp() / 1_000_000)?;
        let unchanged = || -> Result<()> {
            cancelled()?;
            ensure!(
                Settings::load() == cfg && isolate::identity(pid)? == id,
                "профиль или настройки изменились"
            );
            Ok(())
        };
        let offered = fresh_pending(&id, &self.root, &self.alt);
        if !manual && !cfg.auto && offered.as_ref().is_some_and(|o| o.relevant(trigger)) {
            report(100, "ожидание замены", "");
            return Ok(());
        }
        let stop = |latest| {
            let _ = fs::remove_file(pending());
            report(100, stopped_message(latest), "");
            Ok(())
        };
        if let WatchRequest::Accept(key) = request {
            let offer = offered.context("нет актуальной замены")?.confirmed(key)?;
            let a = offer.name.clone();
            let opt = Options::load(&self.root)?;
            unchanged()?;
            let cached = recent_pair(
                &offer.text,
                &id,
                &a,
                &self.alt,
                cfg.width,
                stamp() / 1_000_000,
            );
            let n = if cached.is_some() { 3 } else { 5 };
            report(
                30,
                if n == 3 {
                    "перепроверка · 3 свежих + 2 недавних"
                } else {
                    "перепроверка · 5 свежих"
                },
                "",
            );
            let (current, check) = manual_pair(self, &opt, &a, n)?;
            unchanged()?;
            ensure!(
                fresh_pending(&id, &self.root, &self.alt).as_ref() == Some(&offer),
                "предложение устарело"
            );
            let current_mask = checked_faults(&current, n)?;
            let latest = faults(&last_pair(&current));
            if !offer.relevant(current_mask & latest) {
                return stop(latest);
            }
            return match accept_baseline(cached, current, check) {
                Ok(None) => stop(latest),
                Ok(Some(current)) => self.apply_alternative(cfg, pid, &a, &current, Some(&offer)),
                Err(e) => {
                    let _ = fs::remove_file(pending());
                    Err(e)
                }
            };
        }
        let mut list = profiles(&self.root);
        let pool = Pool::load(&list);
        list.retain(|a| a != &self.alt && isolate::watchable(&self.root, a));
        pool.select(&mut list, "watch");
        let table = read(vault().join("comparison.txt"));
        let preferred = shortlist(&list, &self.alt, &table);
        unchanged()?;
        let old = measure(&self.alt, 3, -1, 0)?;
        let sampled = Instant::now();
        unchanged()?;
        let previous = ProfileStats::new(&old);
        let previous_mask = checked_faults(&old, 3)?;
        let confirmed = trigger & previous_mask;
        if confirmed == 0 {
            return stop(previous_mask);
        }
        let mut fallback = None;
        if !list.is_empty() {
            let opt = Options::load(&self.root)?;
            let mut timings = queue::Timings::load(&self.root);
            let order = timings.order(&list, &preferred);
            let recent = std::sync::OnceLock::new();
            let name = |i: usize| list.get(i).context("неизвестный профиль в очереди");
            let batch = queue::run(
                &list,
                cfg.width.min(2),
                &order,
                |i, lane, token| {
                    token.check()?;
                    unchanged()?;
                    opt.test_with(&self.root, name(i)?, lane, 3, token)
                },
                |i, lane, sample, token| {
                    let stats = ProfileStats::new(sample);
                    if !stats.qualified(3) || replacement(&previous, &stats) != Replacement::Better
                    {
                        return Ok(None);
                    }
                    token.check()?;
                    unchanged()?;
                    // Complete the candidate's three fresh readings with a second
                    // independent launch. Refresh a stale baseline in full.
                    let reuse = sampled.elapsed() <= ms(FAST_MS);
                    let (now, extra) = pair(
                        token,
                        |token| {
                            routed_with(
                                &self.alt,
                                ProbePlan::Reading(if reuse { 2 } else { 5 }),
                                -1,
                                0,
                                None,
                                token,
                            )
                        },
                        |token| opt.test_with(&self.root, name(i)?, lane, 2, token),
                    )?;
                    unchanged()?;
                    let latest = last_pair(&now);
                    let observed = confirmed
                        & checked_faults(&now, if reuse { 2 } else { 5 })?
                        & faults(&latest);
                    // Stop the whole batch when the original problem disappears.
                    // The coordinator checks the mask again before publishing.
                    if observed == 0 {
                        return Ok(Some(latest));
                    }
                    let result = confirmed_baseline(&old, sample, now, extra.clone());
                    if !cfg.auto && result.is_some() {
                        ensure!(
                            recent.set((i, stamp() / 1_000_000, latest, extra)).is_ok(),
                            "изменился кандидат"
                        );
                    }
                    Ok(result)
                },
                |_, _| {},
            )?;
            unchanged()?;
            ensure!(
                active(&self.root)? == Some(pid),
                "основной профиль изменился"
            );
            if let Err(e) = timings.save(&list, &batch.elapsed) {
                log(
                    vault().join("service.log"),
                    &format!("История времени: {e}"),
                );
            }
            if let Some((i, current)) = batch.found {
                let latest = faults(&last_pair(&current));
                let observed = confirmed & faults(&current) & latest;
                if observed == 0 || current[0].len() != 5 {
                    return stop(latest);
                }
                let a = name(i)?;
                unchanged()?;
                if !cfg.auto {
                    let (j, sampled_at, previous, candidate) =
                        recent.into_inner().context("нет подтверждения замены")?;
                    ensure!(i == j, "изменился кандидат");
                    let offer = format!(
                        "{id}\n{a}\n{}\n{sampled_at}\n{}\n{}\n{observed}",
                        cfg.width,
                        row(&self.alt, &previous),
                        row(a, &candidate)
                    );
                    atomic(pending(), offer)?;
                    if let Err(e) = unchanged() {
                        let _ = fs::remove_file(pending());
                        return Err(e);
                    }
                    report(100, &format!("замена готова · {}", short(a)), "");
                    return Ok(());
                }
                report(90, &format!("найдена замена · {}", short(a)), "");
                cancel::USER.wait(ms(2400))?;
                unchanged()?;
                let latest = measure(&self.alt, 1, -1, 0)?;
                let needed = still_needed(observed, &latest, online)?;
                unchanged()?;
                if !needed {
                    return stop(faults(&latest));
                }
                return self.apply_alternative(cfg, pid, a, &current, None);
            }
            fallback = batch
                .samples
                .iter()
                .zip(&list)
                .filter_map(|(s, a)| {
                    let stats = ProfileStats::new(s);
                    (stats.qualified(3)
                        && replacement(&previous, &stats) == Replacement::Compromise)
                        .then_some((short(a), stats.score))
                })
                .min_by_key(|&(_, cost)| cost)
                .map(|(a, _)| a);
        }
        unchanged()?;
        let _ = fs::remove_file(pending());
        if let Some(name) = fallback {
            report(100, &format!("только вручную · {name}"), "")
        } else {
            report(100, "лучшей замены нет", "")
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn readings(n: usize) -> Series {
        let mut s = Series::default();
        for (lane, value) in s.iter_mut().zip([120, 100, 60]) {
            *lane = vec![value; n]
        }
        for v in &mut s[3..6] {
            v.push(100)
        }
        s
    }
    fn broken(n: usize) -> Series {
        let mut s = readings(n);
        s[1].fill(-1);
        s
    }
    #[test]
    #[ignore = "UAC, isolated hotkey timings, no switch"]
    fn live_manual_pair() -> Result<()> {
        // SAFETY: IsUserAnAdmin takes no arguments or caller-owned buffers.
        ensure!(unsafe { IsUserAnAdmin() } != 0);
        let mut f = fs::File::create_new("pair.log")?;
        let result = (|| -> Result<()> {
            // SAFETY: the UTF-16 mutex name lives through CreateMutexW.
            let gate = Handle(unsafe {
                CreateMutexW(
                    null(),
                    0,
                    w(format!(r"Local\HappyZapretJob-{}", sid()?)).as_ptr(),
                )
            });
            ensure!(!gate.0.is_null());
            // SAFETY: gate owns the open mutex handle until the wait returns.
            ensure!(matches!(unsafe { WaitForSingleObject(gate.0, 0) }, 0 | 128));
            let mut p = Profile::load()?;
            p.detect()?;
            let pid = active(&p.root)?.context("no primary")?;
            ensure!(isolate::managed(pid) && short(&p.alt) == "ALT11");
            let alt = "general (ALT5)";
            ensure!(profiles(&p.root).iter().any(|a| a == alt));
            let opt = Options::load(&p.root)?;
            for n in [5, 3, 3, 5, 5, 3, 3, 5] {
                ensure!(
                    process_snapshot("cs2.exe", true)?.is_empty() && active(&p.root)? == Some(pid)
                );
                let t = Instant::now();
                let (current, check) = manual_pair(&p, &opt, alt, n)?;
                writeln!(
                    f,
                    "{n};{};{};{}",
                    t.elapsed().as_millis(),
                    row(&p.alt, &current),
                    row(alt, &check)
                )?;
                ensure!(active(&p.root)? == Some(pid) && isolate::managed(pid));
            }
            Ok(())
        })();
        writeln!(f, "end;{result:?}")?;
        result
    }

    #[test]
    fn confirmation_never_follows_a_different_publication() -> Result<()> {
        let publication = |id: &str, name: &str, time| Offer {
            text: format!("{id}\ngeneral ({name})"),
            written: UNIX_EPOCH + ms(time),
            name: format!("general ({name})"),
            faults: None,
        };
        let shown = publication("pid", "ALT7", 123).ticket();
        let request = shown.request();
        let (mode, key) = worker_mode(&request)?;
        assert_eq!(mode, "accept");
        let Some(WatchRequest::Accept(key)) = key else {
            bail!("missing confirmation")
        };
        assert_eq!(
            publication("pid", "ALT7", 123).confirmed(key)?.name,
            "general (ALT7)"
        );
        for replacement in [
            publication("pid", "ALT9", 123),
            publication("next", "ALT7", 123),
            publication("pid", "ALT7", 124),
        ] {
            assert_ne!(replacement.ticket().signal(), shown.signal());
            assert!(replacement.confirmed(key).is_err());
        }
        assert_ne!(shown.signal(), 0);
        assert!(worker_mode("accept").is_err());
        assert!(worker_mode("accept\n").is_err());
        assert!(worker_mode("accept\nALT7").is_err());
        assert!(worker_mode(&format!("{request}\nwatch")).is_err());
        assert!(worker_mode("watch").is_err());
        Ok(())
    }

    #[test]
    fn monitor_request_is_bound_to_faults_process_time_and_settings() -> Result<()> {
        let id = "13-18-22";
        let cfg = Settings::parse("2 1 0");
        let command = monitor_request(cfg, id, 2, 1000);
        let dir = env::temp_dir().join(format!("hz-mode-{}", stamp()));
        fs::create_dir(&dir)?;
        let path = dir.join("mode.txt");
        atomic(path.clone(), &command)?;
        let actual = read(&path);
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        assert_eq!(worker_mode(&actual)?, worker_mode(&command)?);
        for invalid in ["watch\r\n123", "accept ", "watch 123", " accept\n"] {
            assert!(worker_mode(invalid).is_err());
        }
        let (mode, req) = worker_mode(&command)?;
        assert_eq!(mode, "watch");
        let req = req.context("no monitor request")?;
        let confirmed = req.validate(cfg, id, 1001)?;
        assert_eq!(confirmed & faults(&broken(3)), 2);
        let mut changed = readings(3);
        changed[2].fill(400);
        assert_eq!(confirmed & faults(&changed), 0);
        assert_eq!(
            stopped_message(faults(&changed)),
            "сбой изменился · профиль сохранён"
        );
        assert_eq!(
            stopped_message(faults(&readings(1))),
            "соединение восстановилось"
        );
        for other in ["2 0 0", "2 1 1", "1 1 0"] {
            assert!(req.validate(Settings::parse(other), id, 1001).is_err());
        }
        assert!(req.validate(cfg, "13-18-24", 1001).is_err());
        assert!(req.validate(cfg, id, 999).is_err());
        assert!(req.validate(cfg, id, 1000 + REQUEST_TTL_MS).is_err());
        for invalid in [
            "",
            "13-18-22 0 2 0 1000",
            "13-18-22 64 2 0 1000",
            "13-18-22 1 2 1 1000\n",
            "13-18-22 1 3 0 1000",
            "13-18-22 2 2 0",
            "bad 2 2 0 1000",
        ] {
            assert!(worker_mode(&format!("watch\n{invalid}")).is_err());
        }
        Ok(())
    }

    #[test]
    fn hotkey_uses_only_the_current_unexpired_offer() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-offer-{}", stamp()));
        fs::create_dir(&dir)?;
        let path = dir.join("replacement.txt");
        let expired = dir.join("offer-expired");
        let text = format!(
            "pid\ngeneral (ALT9)\n2\n1000\n{}\n{}",
            row("ALT11", &broken(2)),
            row("ALT9", &readings(2))
        );
        fs::write(&path, &text)?;
        let written = fs::metadata(&path)?.modified()?;
        let snapshot = |now| offer_snapshot(&path, &expired, now);
        let offer = snapshot(written).context("offer missing")?;
        assert!(offer.belongs_to("pid", "general (ALT11)"));
        assert!(!offer.belongs_to("newpid", "general (ALT11)"));
        assert!(!offer.belongs_to("pid", "general (ALT5)"));
        assert!(!offer.belongs_to("pid", "general (ALT9)"));
        assert_eq!(offer.faults, Some(2));
        assert!(offer.relevant(faults(&broken(5))));
        assert!(!offer.relevant(faults(&readings(5))));
        assert!(!offer.relevant(4));
        let marker = offer.ticket().key;
        assert_eq!(snapshot(written + ms(OFFER_TTL_MS - 1)), Some(offer));
        assert!(snapshot(written + ms(OFFER_TTL_MS)).is_none());
        assert!(snapshot(written - ms(1)).is_none());
        fs::write(&expired, "")?;
        let set_time = |file: &Path, time| {
            fs::File::options()
                .write(true)
                .open(file)?
                .set_modified(time)
        };
        set_time(&expired, written + ms(2000))?;
        assert!(snapshot(written + ms(3000)).is_none());
        assert_eq!(read(&path), text);
        set_time(&path, written + ms(4000))?;
        assert!(snapshot(written + ms(5000)).is_some());
        fs::write(&expired, &marker)?;
        set_time(&expired, written + ms(6000))?;
        // The decline landed after the replacement. It cannot suppress the
        // replacement, even if the same candidate was proposed again.
        assert!(snapshot(written + ms(7000)).is_some());
        set_time(&path, written)?;
        assert!(snapshot(written + ms(7000)).is_none());
        fs::remove_file(&expired)?;
        for invalid in ["pid\n", "pid\nALT9\ninvalid", "pid\nALT9\n2\n1000\nbroken"] {
            fs::write(&path, invalid)?;
            assert!(snapshot(SystemTime::now() + ms(1000)).is_none());
        }
        fs::write(&path, "pid\ngeneral (ALT9)")?;
        let legacy = snapshot(SystemTime::now() + ms(1000)).context("legacy offer missing")?;
        assert!(legacy.belongs_to("pid", "general (ALT11)"));
        assert_eq!(legacy.faults, None);
        assert!(legacy.relevant(2));
        assert!(!legacy.relevant(0));
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn incomplete_readings_never_report_a_recovery_or_trigger_a_change() -> Result<()> {
        for n in [1, 2, 3, 5] {
            assert_eq!(checked_faults(&readings(n), n)?, 0);
            assert_eq!(checked_faults(&broken(n), n)?, 2);
            for lane in 0..6 {
                let mut sample = readings(n);
                for value in [-2, PROBE_LIMIT + 1] {
                    set_first(&mut sample, lane, value)?;
                    assert!(checked_faults(&sample, n).is_err());
                }
                sample.get_mut(lane).context("missing service")?.clear();
                assert!(checked_faults(&sample, n).is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn automatic_switch_aborts_on_recovery_changed_fault_or_network_loss() -> Result<()> {
        let mask = faults(&broken(5));
        let no_probe = || -> bool { panic!("existing connectivity known") };
        assert!(still_needed(mask, &broken(1), no_probe)?);
        assert!(!still_needed(mask, &readings(1), no_probe)?);
        let mut other = readings(1);
        other[2].fill(450);
        assert!(!still_needed(mask, &other, no_probe)?);
        assert!(still_needed(mask, &Series::default(), no_probe).is_err());
        let mut offline = readings(1);
        for row in &mut offline[..6] {
            row.fill(-1);
        }
        assert!(still_needed(mask, &offline, || false).is_err());
        Ok(())
    }
    #[test]
    fn hotkey_expiry_and_identity() {
        let offer = format!(
            "pid\nALT9\n2\n1000\n{}\n{}",
            row("ALT11", &broken(2)),
            row("ALT9", &readings(2))
        );
        let recent = |s: &str, t| recent_pair(s, "pid", "ALT9", "ALT11", 2, t);
        assert!(recent(&offer, 11_000).is_some());
        assert!(recent(&format!("{offer}\n2"), 11_000).is_some());
        assert!(recent(&format!("{offer}\n4"), 11_000).is_none());
        for time in [999, 11_001, 900_000] {
            assert!(recent(&offer, time).is_none());
        }
        for invalid in [
            offer.replace("pid", "other"),
            offer.replace("ALT11", "ALT8"),
            offer.replace("ALT9", "ALT1"),
            offer.replace("\n2\n", "\n4\n"),
            offer.replace("120", "2501"),
            offer.replace("120", "-1"),
            format!("{offer}\nextra"),
            String::from("pid\nALT9"),
        ] {
            assert!(recent(&invalid, 2000).is_none());
        }
        let mut s = broken(5);
        s[2] = vec![10, 20, 30, 40, 50];
        s[4] = vec![1, 2];
        let tail = last_pair(&s);
        assert_eq!(tail[2], [40, 50]);
        assert_eq!(tail[4], [2]);
    }

    fn set_first(series: &mut Series, lane: usize, value: i32) -> Result<()> {
        *series
            .get_mut(lane)
            .and_then(|row| row.first_mut())
            .context("missing sample")? = value;
        Ok(())
    }

    #[test]
    fn quick_accept_requires_live_improvement_and_combined_verification() -> Result<()> {
        let cache = || Some((broken(2), readings(2)));
        let baseline =
            accept_baseline(cache(), broken(3), readings(3))?.context("missing baseline")?;
        assert_eq!(baseline[1], [-1; 5]);
        Verification::Watch(&baseline).check(&readings(5))?;
        assert!(accept_baseline(cache(), readings(3), readings(3))?.is_none());
        assert!(accept_baseline(None, broken(3), readings(3)).is_err());
        assert!(accept_baseline(None, broken(5), readings(5))?.is_some());
        for (n, cached) in [(5, None), (3, cache())] {
            let mut recovering = broken(n);
            for value in recovering[1].iter_mut().rev().take(2) {
                *value = 100;
            }
            assert!(accept_baseline(cached.clone(), recovering, readings(n))?.is_none());
            let mut fading = readings(n);
            for value in fading[1].iter_mut().rev().take(2) {
                *value = 600;
            }
            assert!(accept_baseline(cached, broken(n), fading).is_err());
        }
        let mut other = readings(3);
        other[2].fill(400);
        assert!(accept_baseline(cache(), other, readings(3)).is_err());
        let mut slow = readings(3);
        slow[0].fill(610);
        assert!(accept_baseline(cache(), broken(3), slow).is_err());
        for lane in 0..6 {
            let mut bad = readings(3);
            set_first(&mut bad, lane, -1)?;
            assert!(accept_baseline(cache(), broken(3), bad).is_err());
            let mut failed = readings(2);
            set_first(&mut failed, lane, -1)?;
            assert!(accept_baseline(Some((broken(2), failed)), broken(3), readings(3)).is_err());
        }
        Ok(())
    }

    #[test]
    fn symptoms_must_overlap() -> Result<()> {
        let clean = readings(1);
        assert_eq!(faults(&clean), 0);
        for i in 0..6 {
            let mut first = clean.clone();
            set_first(&mut first, i, -1)?;
            assert_eq!(faults(&first), 1 << i);
            for j in 0..6 {
                let mut second = clean.clone();
                set_first(&mut second, j, -1)?;
                assert_eq!(faults(&first) & faults(&second) != 0, i == j);
            }
        }
        let mut edge = clean;
        for (i, bound) in [600, 600, 201].into_iter().enumerate() {
            set_first(&mut edge, i, bound - 1)?;
            assert_eq!(faults(&edge), 0);
            set_first(&mut edge, i, bound)?;
            assert_eq!(faults(&edge), 1 << i);
            set_first(&mut edge, i, bound - 1)?;
        }
        Ok(())
    }
    #[test]
    fn recovery_overrides_the_three_old_errors_and_stale_baseline_is_replaced() -> Result<()> {
        for n in [2, 5] {
            let good = confirmed_baseline(&broken(3), &readings(3), readings(n), readings(2))
                .context("missing baseline")?;
            assert!(!ProfileStats::new(&good).unhealthy());
            let saved = confirmed_baseline(&broken(3), &readings(3), broken(n), readings(2))
                .context("missing baseline")?;
            assert_eq!(saved[1], [-1; 5]);
            assert!(ProfileStats::new(&saved).unhealthy());
            let mut fail = readings(2);
            set_first(&mut fail, 5, -1)?;
            assert!(confirmed_baseline(&broken(3), &readings(3), broken(n), fail).is_none());
            let mut unrelated = readings(n);
            set_first(&mut unrelated, 4, -1)?;
            assert!(confirmed_baseline(&broken(3), &readings(3), unrelated, readings(2)).is_none());
        }
        Ok(())
    }
    #[test]
    fn fresh_confirmation_cannot_hide_recent_recovery_or_a_slow_alternative() -> Result<()> {
        // Healthy final two rounds must override the older three failures.
        let mut recovered = broken(5);
        for value in recovered[1].iter_mut().skip(3) {
            *value = 110;
        }
        let good = confirmed_baseline(&broken(3), &readings(3), recovered, readings(2))
            .context("missing baseline")?;
        assert!(!ProfileStats::new(&good).unhealthy());
        for (i, bound) in [600, 600, 201].into_iter().enumerate() {
            let mut slow = readings(2);
            // Still under the p95 ceiling when merged into five readings.
            slow.get_mut(i).context("missing lane")?.fill(bound);
            assert!(confirmed_baseline(&broken(3), &readings(3), broken(2), slow).is_none());
        }
        let mut incomplete = readings(2);
        incomplete[3].clear();
        assert!(confirmed_baseline(&broken(3), &readings(3), broken(2), incomplete).is_none());
        let dir = env::temp_dir().join(format!("hz-offer-pair-{}", stamp()));
        fs::create_dir(&dir)?;
        let path = dir.join("replacement.txt");
        let expired = dir.join("offer-expired");
        let mut incomplete = broken(2);
        incomplete[5].clear();
        for invalid in [readings(2), incomplete] {
            let text = format!(
                "pid\ngeneral (ALT9)\n2\n1000\n{}\n{}",
                row("ALT11", &invalid),
                row("ALT9", &readings(2))
            );
            fs::write(&path, text)?;
            let written = fs::metadata(&path)?.modified()?;
            assert!(offer_snapshot(&path, &expired, written).is_none());
        }
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn monitor_keeps_every_critical_failure_and_rechecks_after_switch() -> Result<()> {
        let old = broken(5);
        let fresh = readings(5);
        assert!(confirms(&old, &fresh));
        assert!(!confirms(&old, &readings(3)));
        assert!(!confirms(&fresh, &fresh));
        for i in 0..6 {
            let mut bad = fresh.clone();
            set_first(&mut bad, i, -1)?;
            assert!(!confirms(&old, &bad));
            assert!(Verification::Watch(&old).check(&bad).is_err());
            assert!(confirms(&bad, &fresh));
        }
        Verification::Watch(&old).check(&fresh)
    }
    #[test]
    fn hotkey_uses_only_one_concurrent_pair_and_joins_both_even_on_failure() -> Result<()> {
        let (a, b) = std::sync::mpsc::channel();
        let (c, d) = std::sync::mpsc::channel();
        let (old, new) = pair(
            &cancel::USER,
            move |_| {
                a.send(())?;
                d.recv_timeout(ms(1000))?;
                Ok(broken(5))
            },
            |_| {
                b.recv_timeout(ms(1000))?;
                c.send(())?;
                Ok(readings(5))
            },
        )?;
        assert!(confirms(&old, &new));
        let done = std::sync::atomic::AtomicBool::new(false);
        assert!(pair(
            &cancel::USER,
            |_| {
                thread::sleep(ms(20));
                done.store(true, std::sync::atomic::Ordering::Release);
                Ok(broken(5))
            },
            |_| bail!("launch failed")
        )
        .is_err());
        assert!(done.into_inner());
        Ok(())
    }
    #[test]
    fn failed_pair_stops_the_other_probe_and_keeps_original_error() -> Result<()> {
        for fail_current in [true, false] {
            let gate = std::sync::Barrier::new(2);
            let probe = |token: &cancel::Token, broken: bool| -> Result<Series> {
                gate.wait();
                if broken {
                    bail!("simulated startup error")
                }
                token.wait(ms(3000))?;
                bail!("second probe ran to timeout")
            };
            let start = Instant::now();
            let result = pair(
                &cancel::USER,
                |t| probe(t, fail_current),
                |t| probe(t, !fail_current),
            );
            let Err(error) = result else {
                bail!("unexpected success")
            };
            assert_eq!(error.to_string(), "simulated startup error");
            assert!(start.elapsed() < ms(1500));
            cancel::USER.check()?;
        }
        Ok(())
    }
    #[test]
    fn cooldown_does_not_mask_a_new_fault_profile_or_mode() -> Result<()> {
        let path = env::temp_dir().join(format!("hz-{}-retry", stamp()));
        let mut cfg = Settings::parse("2 1 0");
        let key = cooldown_key(cfg, "12-13", 2);
        fs::write(&path, &key)?;
        assert!(cooling(&path, &key));
        assert!(!cooling(&path, &cooldown_key(cfg, "12-13", 4)));
        assert!(!cooling(&path, &cooldown_key(cfg, "12-14", 2)));
        cfg.auto = true;
        assert!(!cooling(&path, &cooldown_key(cfg, "12-13", 2)));
        fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(SystemTime::now() - ms(121000))?;
        assert!(!cooling(&path, &key));
        fs::remove_file(path)?;
        Ok(())
    }
}
