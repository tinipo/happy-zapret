use super::*;
use std::collections::BTreeMap;

// Persist only names and counters. The installed .bat list is always authoritative.
#[derive(Clone, Default)]
pub struct Pool {
    next: u64,
    // Last full scan: prior ticket, or zero for a new admission.
    last: BTreeMap<String, u64>,
    misses: BTreeMap<String, u8>,
    hidden: BTreeMap<String, u64>,
}
impl Pool {
    pub fn load(list: &[String]) -> Self {
        // A preview never changes files. Only a full scan can commit history.
        Self::read_in(&vault(), list, false).unwrap_or_default()
    }
    pub(super) fn for_scan(list: &[String]) -> Result<Self> {
        Self::read_in(&vault(), list, true)
            .context("Не удалось прочитать или сохранить скрытый пул")
    }
    fn read_in(dir: &Path, list: &[String], preserve_invalid: bool) -> Result<Self> {
        let file = dir.join("pool.json");
        match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
            Ok(meta) => ensure!(
                meta.is_file() && meta.file_attributes() & 0x400 == 0,
                "Проверьте файл pool.json"
            ),
        }
        // A sharing violation must never masquerade as an empty queue. Save
        // malformed data byte-for-byte before allowing a new full scan.
        let data = fs::read(file)?;
        let decoded = std::str::from_utf8(&data)
            .ok()
            .and_then(|s| Self::try_decode(s.trim_start_matches('\u{feff}')));
        let Some(mut p) = decoded else {
            if preserve_invalid {
                atomic(dir.join("pool.json.bak"), data)?;
            }
            return Ok(Self::default());
        };
        let known = |id: &String| list.iter().any(|a| short(a) == id);
        p.misses.retain(|id, _| known(id));
        p.last.retain(|id, _| known(id));
        p.hidden.retain(|id, _| known(id));
        Ok(p)
    }
    #[cfg(test)]
    fn decode(text: &str) -> Self {
        Self::try_decode(text).unwrap_or_default()
    }
    fn try_decode(text: &str) -> Option<Self> {
        let (next, misses, hidden, last) = serde_json::from_str(text).ok().or_else(|| {
            let (n, m, h) = serde_json::from_str(text).ok()?;
            Some((n, m, h, BTreeMap::new()))
        })?;
        let mut pool = Self {
            next,
            last,
            misses,
            hidden,
        };
        pool.normalize_tickets();
        Some(pool)
    }
    // Keep healthy saved identifiers, including gaps. Repair duplicate/zero
    // tickets and reserve room for another admission if the counter ran out.
    fn normalize_tickets(&mut self) {
        let mut tickets: Vec<_> = self.hidden.values_mut().collect();
        // Stable sort preserves profile-name order for damaged files with ties.
        tickets.sort();
        if let Some(max) = tickets.last() {
            self.next = self.next.max(**max);
        }
        if self.next == u64::MAX
            || tickets.first().is_some_and(|v| **v == 0)
            || tickets
                .windows(2)
                .any(|pair| matches!(pair, [a,b] if a == b))
        {
            self.next = tickets.len() as u64;
            for (index, ticket) in tickets.into_iter().enumerate() {
                *ticket = index as u64 + 1;
            }
        }
    }
    fn encode(&self) -> Result<String> {
        Ok(serde_json::to_string(&(
            self.next,
            &self.misses,
            &self.hidden,
            &self.last,
        ))?)
    }
    pub fn save(&self) -> Result<()> {
        self.save_in(&vault())
    }
    pub fn save_in(&self, dir: &Path) -> Result<()> {
        atomic(dir.join("pool.json"), self.encode()?)
    }
    pub fn select(&self, list: &mut Vec<String>, mode: &str) {
        match mode {
            "quick" => {
                list.retain(|a| !self.contains(short(a)));
                return;
            }
            "scan" | "connected" | "watch" => {}
            _ => return, // A specific profile can still be selected manually.
        }
        // Select by ticket, but keep the installed profiles in their original order.
        let mut tickets: Vec<_> = list
            .iter()
            .filter_map(|a| self.hidden.get(short(a)).copied())
            .collect();
        tickets.sort_unstable();
        tickets.truncate(2);
        list.retain(|a| {
            self.hidden
                .get(short(a))
                .is_none_or(|id| tickets.contains(id))
        });
    }
    pub fn finish(&mut self, mut outcomes: Vec<(&String, bool)>, connected: bool) {
        self.last.clear();
        outcomes.sort_by_key(|(name, _)| {
            let ticket = self.hidden.get(short(name)).copied();
            (ticket.is_none(), ticket)
        });
        for (name, failed) in outcomes {
            if connected || self.contains(short(name)) || !failed {
                self.record(name, failed)
            }
        }
    }
    fn record(&mut self, name: &str, failed: bool) {
        let key = short(name);
        let old = self.hidden.remove(key);
        if let Some(id) = old {
            self.last.insert(key.into(), id);
        }
        let count = self.misses.remove(key).unwrap_or(0).saturating_add(1);
        if !failed {
            return;
        }
        if old.is_some() || count >= 3 {
            self.last.entry(key.into()).or_insert(0);
            if self.next == u64::MAX {
                self.normalize_tickets();
            }
            self.next += 1;
            self.hidden.insert(key.into(), self.next);
        } else {
            self.misses.insert(key.into(), count);
        }
    }
    pub fn badge(&self, key: &str) -> Option<String> {
        let last = self.last.get(key);
        let Some(ticket) = self.hidden.get(key) else {
            return last.filter(|&&old| old != 0).map(|_| "вышел".into());
        };
        // Queue rank is independent of the comparison table's sort and page.
        let rank = 1 + self.hidden.values().filter(|&v| v < ticket).count();
        let state = match last {
            Some(0) => "добавлен",
            Some(_) => "повтор",
            None => "в очереди",
        };
        Some(format!("#{rank} · {state}"))
    }
    pub fn skipped(&self, key: &str) -> bool {
        self.contains(key) && !self.last.contains_key(key)
    }
    #[cfg(test)]
    pub fn example() -> Self {
        Self::decode(
            r#"[14,{},{"ALT8":13,"SIMPLE FAKE ALT":12,"FAKE TLS AUTO ALT":14},{"ALT8":10,"ALT5":11,"FAKE TLS AUTO ALT":0}]"#,
        )
    }
    pub fn contains(&self, id: &str) -> bool {
        self.hidden.contains_key(id)
    }
    #[cfg(feature = "terminal")]
    pub fn hidden_count(&self) -> usize {
        self.hidden.len()
    }
}
#[test]
#[cfg(feature = "terminal")]
fn hidden_pool_count_includes_only_queued_profiles() {
    let mut p = Pool::default();
    p.record("general (ALT)", true);
    p.record("general (ALT)", true);
    assert_eq!(p.hidden_count(), 0);
    p.record("general (ALT)", true);
    assert_eq!(p.hidden_count(), 1);
    p.record("general (ALT)", false);
    assert!(p.badge("ALT").is_some());
    assert_eq!(p.hidden_count(), 0);
}

#[test]
fn rotation() -> Result<()> {
    let names = ["ALT9", "ALT4", "ALT2", "ALT8", "ALT"].map(|s| format!("general ({s})"));
    let mut p = Pool::default();
    for _ in 0..2 {
        for n in &names[..4] {
            p.record(n, true)
        }
    }
    assert!(p.hidden.is_empty());
    p.record("ALT", true);
    p.record("ALT", false);
    for n in &names[..4] {
        p.record(n, true)
    }
    let mut p = Pool::decode(&p.encode()?);
    let mut list = names.to_vec();
    p.select(&mut list, "scan");
    assert_eq!(list, [names[0].clone(), names[1].clone(), names[4].clone()]);
    p.select(&mut list, "quick");
    assert_eq!(list, [names[4].clone()]);
    p.record("ALT9", true);
    p.record("ALT4", false);
    assert_eq!(p.hidden.get("ALT9"), Some(&5));
    let mut list = names.to_vec();
    p.select(&mut list, "scan");
    assert_eq!(list, names[1..]);
    assert!(p.misses.is_empty());
    let mut list = names.to_vec();
    Pool::default().select(&mut list, "scan");
    assert_eq!(list, names);
    p.finish(
        vec![(&names[3], true), (&names[2], true), (&names[4], true)],
        false,
    );
    assert_eq!(p.hidden.get("ALT2"), Some(&6));
    assert_eq!(p.hidden.get("ALT8"), Some(&7));
    assert!(p.misses.is_empty());
    p.finish(vec![(&names[0], false)], true);
    assert!(!p.contains("ALT9"));
    let p = Pool::decode(&p.encode()?);
    assert_eq!(p.badge("ALT9").as_deref(), Some("вышел"));
    assert_eq!(p.badge("ALT2").as_deref(), Some("#1 · в очереди"));
    assert_eq!(p.badge("ALT8").as_deref(), Some("#2 · в очереди"));
    Ok(())
}

#[test]
fn completed_scans_and_recovery() -> Result<()> {
    let id = String::from("general (ALT3)");
    let mut pool = Pool::default();
    for _ in 0..3 {
        pool.finish(vec![(&id, true)], false);
    }
    assert!(!pool.contains("ALT3"));
    for failed in [true, true, false, true, true] {
        pool.finish(vec![(&id, failed)], true);
    }
    assert!(!pool.contains("ALT3"));
    pool.finish(vec![(&id, true)], true);
    assert_eq!(pool.badge("ALT3").as_deref(), Some("#1 · добавлен"));
    pool.finish(vec![(&id, true)], true);
    assert_eq!(pool.badge("ALT3").as_deref(), Some("#1 · повтор"));
    let mut pool = Pool::decode(&pool.encode()?);
    pool.finish(vec![(&id, false)], true);
    assert_eq!(pool.badge("ALT3").as_deref(), Some("вышел"));
    assert!(!pool.contains("ALT3"));
    pool.finish(vec![(&id, false)], true);
    assert!(pool.badge("ALT3").is_none());
    Ok(())
}

#[test]
fn queue_positions_follow_admission_rotation_and_exit_across_reloads() -> Result<()> {
    let mut pool = Pool::decode(r#"[81,{"D":2},{"A":23,"B":57,"C":81},{}]"#);
    let [a, b, d] = ["A", "B", "D"].map(String::from);
    assert_eq!(pool.badge("A").as_deref(), Some("#1 · в очереди"));
    assert_eq!(pool.badge("B").as_deref(), Some("#2 · в очереди"));
    assert_eq!(pool.badge("C").as_deref(), Some("#3 · в очереди"));
    pool.finish(vec![(&d, true), (&b, true), (&a, false)], true);
    let mut pool = Pool::decode(&pool.encode()?);
    assert_eq!(pool.badge("A").as_deref(), Some("вышел"));
    assert_eq!(pool.badge("C").as_deref(), Some("#1 · в очереди"));
    assert_eq!(pool.badge("B").as_deref(), Some("#2 · повтор"));
    assert_eq!(pool.badge("D").as_deref(), Some("#3 · добавлен"));
    assert_eq!(
        ["C", "B", "D"].map(|k| pool.hidden.get(k).copied()),
        [Some(81), Some(82), Some(83)]
    );
    pool.finish(vec![(&b, false)], true);
    assert!(pool.badge("A").is_none());
    assert_eq!(pool.badge("D").as_deref(), Some("#2 · в очереди"));
    Ok(())
}

#[test]
fn queue_positions_match_a_fifo_over_thousands_of_updates() -> Result<()> {
    use std::collections::VecDeque;
    let names = (0..24).map(|i| format!("ALT{i}")).collect::<Vec<_>>();
    let mut waiting = VecDeque::new();
    let mut p = Pool::default();
    for step in 0..2500 {
        let id = (step * 7 + step / 11) % names.len();
        let key = names.get(id).context("invalid test index")?;
        let failed = step % 5 != 0;
        if let Some(i) = waiting.iter().position(|&n| n == id) {
            waiting.remove(i);
            p.record(key, failed);
        } else {
            if failed {
                p.record(key, true);
                p.record(key, true);
                assert!(!p.contains(key));
            }
            p.record(key, failed);
        }
        if failed {
            waiting.push_back(id);
        }
        if step % 13 == 0 {
            p = Pool::decode(&p.encode()?);
        }
        assert_eq!(waiting.len(), p.hidden.len());
        for (i, &id) in waiting.iter().enumerate() {
            let badge = p
                .badge(names.get(id).context("invalid test index")?)
                .context("missing badge")?;
            assert!(
                badge.starts_with(&format!("#{} · ", i + 1)),
                "step {step}: {badge}"
            );
        }
    }
    Ok(())
}

#[test]
fn queue_positions_repair_damaged_tickets_without_skipping_or_duplicating() {
    let mut pool = Pool::decode(r#"[1,{},{"C":5,"D":5,"A":0,"B":5},{"X":0}]"#);
    for (i, key) in ["A", "B", "C", "D"].iter().enumerate() {
        assert_eq!(pool.hidden.get(*key).copied(), Some((i + 1) as u64));
        assert_eq!(pool.badge(key), Some(format!("#{} · в очереди", i + 1)));
    }
    assert!(pool.badge("X").is_none());
    let mut list = ["C", "B", "D", "A"].map(String::from).to_vec();
    pool.select(&mut list, "scan");
    assert_eq!(list, ["B", "A"]);
    pool.record("B", true);
    assert_eq!(pool.badge("B").as_deref(), Some("#4 · повтор"));
    // Older, three-field files may have a stale next counter.
    let mut legacy = Pool::decode(r#"[1,{"B":2},{"A":8}]"#);
    legacy.record("B", true);
    assert_eq!(legacy.hidden.get("A"), Some(&8));
    assert_eq!(legacy.hidden.get("B"), Some(&9));
    assert!(Pool::decode("invalid").hidden.is_empty());
}

#[test]
fn queue_positions_preserve_fifo_when_tickets_run_out_mid_scan() -> Result<()> {
    let mut pool = Pool::decode(r#"[18446744073709551614,{"D":2},{"A":7,"B":19,"C":35},{}]"#);
    let [a, b, d] = ["A", "B", "D"].map(String::from);
    pool.finish(vec![(&d, true), (&b, true), (&a, true)], true);
    let pool = Pool::decode(&pool.encode()?);
    assert_eq!(pool.badge("C").as_deref(), Some("#1 · в очереди"));
    assert_eq!(pool.badge("A").as_deref(), Some("#2 · повтор"));
    assert_eq!(pool.badge("B").as_deref(), Some("#3 · повтор"));
    assert_eq!(pool.badge("D").as_deref(), Some("#4 · добавлен"));
    assert_eq!(pool.next, 4);
    let mut full = Pool::decode(r#"[18446744073709551615,{},{"A":18446744073709551615}]"#);
    full.record("A", true);
    assert_eq!(full.badge("A").as_deref(), Some("#1 · повтор"));
    Ok(())
}

#[test]
fn queue_loading_distinguishes_missing_locked_and_damaged_state() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = env::temp_dir().join(format!("hz-queue-{}", stamp()));
    fs::create_dir(&dir)?;
    let path = dir.join("pool.json");
    let backup = dir.join("pool.json.bak");
    let names = ["general (ALT)", "general (ALT5)"].map(String::from);
    let read = |save| Pool::read_in(&dir, &names, save);
    assert!(read(true)?.hidden.is_empty());
    assert!(!backup.exists());
    let bytes = b"[2,{},{{";
    fs::write(&path, bytes)?;
    assert!(read(false)?.hidden.is_empty());
    assert!(!backup.exists());
    assert!(read(true)?.hidden.is_empty());
    assert_eq!(fs::read(&path)?, bytes);
    assert_eq!(fs::read(&backup)?, bytes);
    fs::write(&path, "\u{feff}[42,{},{\"ALT\":41,\"ALT9\":42}]")?;
    let lock = fs::File::options().read(true).share_mode(0).open(&path)?;
    assert!(read(true).is_err());
    drop(lock);
    let mut pool = read(true)?;
    assert_eq!(pool.hidden.len(), 1);
    assert_eq!(pool.hidden.get("ALT"), Some(&41));
    pool.record("ALT", true);
    pool.save_in(&dir)?;
    assert_eq!(read(true)?.hidden.get("ALT"), Some(&43));
    assert_eq!(fs::read(&backup)?, bytes);
    fs::remove_file(backup)?;
    fs::remove_file(path)?;
    fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn full_search_takes_two_oldest_even_across_batches() -> Result<()> {
    let names =
        ["ALT4", "ALT7", "EXP", "ALT2", "SIMPLE FAKE", "ALT9"].map(|s| format!("general ({s})"));
    for mode in ["scan", "connected"] {
        for width in [1, 2, 4] {
            for size in 0..=names.len() {
                let mut pool = Pool::default();
                for a in names.iter().rev().take(size) {
                    for _ in 0..3 {
                        pool.record(a, true);
                    }
                }
                let before = pool.encode()?;
                let mut selected = names.to_vec();
                pool.select(&mut selected, mode);
                let actual = selected.chunks(width).flatten().collect::<Vec<_>>();
                let expected = names
                    .iter()
                    .take(names.len() - size)
                    .chain(names.iter().skip(names.len() - size.min(2)))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected, "{mode} x{width}, hidden={size}");
                assert_eq!(pool.encode()?, before);
            }
        }
    }
    Ok(())
}

#[test]
fn wifi_and_standard_share_the_saved_queue() -> Result<()> {
    let mut pool = Pool::decode(r#"[9,{},{"ALT4":9,"ALT2":3,"ALT7":6,"EXP":1},{}]"#);
    let list = ["ALT4", "ALT2", "ALT7", "EXP", "ALT5"].map(String::from);
    let mut wifi = list.to_vec();
    pool.select(&mut wifi, "connected");
    assert_eq!(wifi, ["ALT2", "EXP", "ALT5"]);
    pool.finish(
        wifi.iter().map(|name| (name, name == "ALT2")).collect(),
        true,
    );
    let pool = Pool::decode(&pool.encode()?);
    assert_eq!(pool.badge("EXP").as_deref(), Some("вышел"));
    assert_eq!(pool.badge("ALT7").as_deref(), Some("#1 · в очереди"));
    assert_eq!(pool.badge("ALT4").as_deref(), Some("#2 · в очереди"));
    assert_eq!(pool.badge("ALT2").as_deref(), Some("#3 · повтор"));
    assert_eq!(pool.hidden.get("ALT2"), Some(&10));
    let mut next = list.to_vec();
    pool.select(&mut next, "scan");
    assert_eq!(next, ["ALT4", "ALT7", "EXP", "ALT5"]);
    pool.select(&mut next, "quick");
    assert_eq!(next, ["EXP", "ALT5"]);
    let mut manual = list.to_vec();
    pool.select(&mut manual, "ALT2");
    assert_eq!(manual, list);
    Ok(())
}
