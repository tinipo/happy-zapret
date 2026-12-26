use super::*;
use std::collections::BTreeMap;

// Persist only names and counters. The installed .bat list is always authoritative.
#[derive(Default)]
pub struct Pool {
    next: u64,
    // Last full scan: prior ticket, or zero for a new admission.
    last: BTreeMap<String, u64>,
    misses: BTreeMap<String, u8>,
    hidden: BTreeMap<String, u64>,
}
impl Pool {
    pub fn load(list: &[String]) -> Self {
        let mut p = Self::decode(&read(vault().join("pool.json")));
        let known = |id: &String| list.iter().any(|a| short(a) == id);
        p.misses.retain(|id, _| known(id));
        p.last.retain(|id, _| known(id));
        p.hidden.retain(|id, _| known(id));
        p
    }
    fn decode(text: &str) -> Self {
        let (next, misses, hidden, last) = serde_json::from_str(text).unwrap_or_else(|_| {
            let (n, m, h) = serde_json::from_str(text).unwrap_or_default();
            (n, m, h, BTreeMap::new())
        });
        Self {
            next,
            last,
            misses,
            hidden,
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
        outcomes.sort_by_key(|(name, _)| self.hidden.get(short(name)).copied().unwrap_or(u64::MAX));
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
            self.next += 1;
            self.hidden.insert(key.into(), self.next);
        } else {
            self.misses.insert(key.into(), count);
        }
    }
    pub fn badge(&self, key: &str) -> Option<String> {
        match (self.hidden.get(key), self.last.get(key)) {
            (Some(id), Some(0)) => Some(format!("добавлен #{id}")),
            (Some(id), Some(old)) => Some(format!("повтор #{old} → #{id}")),
            (Some(id), None) => Some(format!("в очереди #{id}")),
            (None, Some(old)) => Some(format!("вышел #{old}")),
            _ => None,
        }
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
}
#[test]
fn rotation() {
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
    let mut p = Pool::decode(&p.encode().unwrap());
    let mut list = names.to_vec();
    p.select(&mut list, "scan");
    assert_eq!(list, [names[0].clone(), names[1].clone(), names[4].clone()]);
    p.select(&mut list, "quick");
    assert_eq!(list, [names[4].clone()]);
    p.record("ALT9", true);
    p.record("ALT4", false);
    assert_eq!(p.hidden["ALT9"], 5);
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
    assert_eq!(p.hidden["ALT2"], 6);
    assert_eq!(p.hidden["ALT8"], 7);
    assert!(p.misses.is_empty());
    p.finish(vec![(&names[0], false)], true);
    assert!(!p.contains("ALT9"));
    let p = Pool::decode(&p.encode().unwrap());
    assert_eq!(p.badge("ALT9").as_deref(), Some("вышел #5"));
    assert_eq!(p.badge("ALT2").as_deref(), Some("в очереди #6"));
}

#[test]
fn completed_scans_and_recovery() {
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
    assert_eq!(pool.badge("ALT3").as_deref(), Some("добавлен #1"));
    pool.finish(vec![(&id, true)], true);
    assert_eq!(pool.badge("ALT3").as_deref(), Some("повтор #1 → #2"));
    let mut pool = Pool::decode(&pool.encode().unwrap());
    pool.finish(vec![(&id, false)], true);
    assert_eq!(pool.badge("ALT3").as_deref(), Some("вышел #2"));
    assert!(!pool.contains("ALT3"));
    pool.finish(vec![(&id, false)], true);
    assert!(pool.badge("ALT3").is_none());
}

#[test]
fn full_search_takes_two_oldest_even_across_batches() {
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
                let before = pool.encode().unwrap();
                let mut selected = names.to_vec();
                pool.select(&mut selected, mode);
                let actual = selected.chunks(width).flatten().collect::<Vec<_>>();
                let expected = names
                    .iter()
                    .take(names.len() - size)
                    .chain(names.iter().skip(names.len() - size.min(2)))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected, "{mode} x{width}, hidden={size}");
                assert_eq!(pool.encode().unwrap(), before);
            }
        }
    }
}

#[test]
fn wifi_and_standard_share_the_saved_queue() {
    let mut pool = Pool::decode(r#"[9,{},{"ALT4":9,"ALT2":3,"ALT7":6,"EXP":1},{}]"#);
    let list = ["ALT4", "ALT2", "ALT7", "EXP", "ALT5"].map(String::from);
    let mut wifi = list.to_vec();
    pool.select(&mut wifi, "connected");
    assert_eq!(wifi, ["ALT2", "EXP", "ALT5"]);
    pool.finish(
        wifi.iter().map(|name| (name, name == "ALT2")).collect(),
        true,
    );
    let pool = Pool::decode(&pool.encode().unwrap());
    assert_eq!(pool.badge("EXP").as_deref(), Some("вышел #1"));
    assert_eq!(pool.badge("ALT2").as_deref(), Some("повтор #3 → #10"));
    let mut next = list.to_vec();
    pool.select(&mut next, "scan");
    assert_eq!(next, ["ALT4", "ALT7", "EXP", "ALT5"]);
    pool.select(&mut next, "quick");
    assert_eq!(next, ["EXP", "ALT5"]);
    let mut manual = list.to_vec();
    pool.select(&mut manual, "ALT2");
    assert_eq!(manual, list);
}
