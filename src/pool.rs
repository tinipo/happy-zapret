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
        atomic(vault().join("pool.json"), self.encode()?)
    }
    pub fn filter(&self, list: &mut Vec<String>) {
        let mut order: Vec<_> = self.hidden.iter().collect();
        order.sort_by_key(|(_, id)| **id);
        list.retain(|a| {
            !self.hidden.contains_key(short(a))
                || order
                    .iter()
                    .take(2)
                    .any(|(name, _)| name.as_str() == short(a))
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
    p.filter(&mut list);
    assert_eq!(list, [names[0].clone(), names[1].clone(), names[4].clone()]);
    p.record("ALT9", true);
    p.record("ALT4", false);
    assert_eq!(p.hidden["ALT9"], 5);
    let mut list = names.to_vec();
    p.filter(&mut list);
    assert_eq!(list, names[1..]);
    assert!(p.misses.is_empty());
    let mut list = names.to_vec();
    Pool::default().filter(&mut list);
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
