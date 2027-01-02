use super::Series;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneStats {
    pub median: i32,
    pub p95: i32,
    pub spread: i32,
    pub jitter: i32,
    pub good: usize,
}

impl LaneStats {
    pub fn new(values: &[i32]) -> Self {
        // The longest stored final is 10 + 10 samples. Legacy data can be longer.
        let mut local = [0; 20];
        let mut large;
        let buf = if values.len() <= local.len() {
            &mut local[..]
        } else {
            large = vec![0; values.len()];
            &mut large[..]
        };
        // At most one successful value per input, so the iterator never runs out.
        let mut output = buf.iter_mut();
        let mut previous = -1;
        let (mut sum, mut pairs) = (0i64, 0usize);
        for &v in values {
            if v >= 0 {
                if let Some(slot) = output.next() {
                    *slot = v;
                }
                if previous >= 0 {
                    sum = sum.saturating_add(i64::from(v.abs_diff(previous)));
                    pairs = pairs.saturating_add(1);
                }
            }
            // A failed request breaks the adjacent pair on both sides.
            previous = v;
        }
        let remaining = output.len();
        let good = buf.len().saturating_sub(remaining);
        let (sorted, _) = buf.split_at_mut(good);
        sorted.sort_unstable();
        let sorted: &[i32] = sorted;
        let (median, p95, spread) = if let [first, .., last] = sorted {
            let at = |i| sorted.get(i).copied().unwrap_or(*last);
            let lo = at(good.saturating_sub(1) / 2);
            let hi = at(good / 2);
            // ceil(0.95 * n) == n - floor(n / 20) without a product.
            let p95 = at(good.saturating_sub(good / 20).saturating_sub(1));
            (lo.midpoint(hi), p95, last.saturating_sub(*first))
        } else if let [only] = sorted {
            (*only, *only, -1)
        } else {
            (-1, -1, -1)
        };
        let jitter = if pairs == 0 {
            -1
        } else {
            (sum as f64 / pairs as f64).round_ties_even() as i32
        };
        Self {
            median,
            p95,
            spread,
            jitter,
            good,
        }
    }

    pub fn variation(&self, jitter: bool) -> i32 {
        if jitter {
            self.jitter
        } else {
            self.spread
        }
    }

    fn tail(&self) -> i32 {
        self.p95.saturating_sub(self.median)
    }
}

// One immutable measurement set per evaluation. Borrowing it prevents a cached
// score from surviving a change to the samples during a rescan or a final.
pub struct ProfileStats<'a> {
    pub samples: &'a Series,
    pub lanes: [LaneStats; 3],
    pub score: i32,
    extra_penalty: i32,
}

impl<'a> ProfileStats<'a> {
    pub fn new(samples: &'a Series) -> Self {
        let [yt, discord, cloud, ..] = samples;
        let lanes = [yt, discord, cloud].map(|values| LaneStats::new(values));
        let extra_penalty: i32 = samples
            .iter()
            .enumerate()
            .skip(3)
            .filter(|(_, values)| values.contains(&-1))
            .map(|(i, _)| if i <= 4 { 1200 } else { 250 })
            .sum();
        let [a, b, c] = lanes;
        let n = samples[0].len();
        // Enforce the persisted bounds for in-memory inputs too. This also
        // bounds every product and sum in the scoring formula below.
        let score = if !(1..=20).contains(&n)
            || samples[..3]
                .iter()
                .flatten()
                .any(|v| !(-1..=60000).contains(v))
            || samples[1].len() != n
            || samples[2].len() != n
            || samples[0].contains(&-1)
            || samples[1].contains(&-1)
        {
            -1
        } else {
            let jitter = c.jitter.max(0);
            let cloud = if c.good == 0 {
                12000
            } else {
                let penalty = 6000 * n.saturating_sub(c.good) / n;
                2 * c.median + 3 * jitter + i32::try_from(penalty).unwrap_or(6000)
            };
            // Cloudflare jitter already accounts for spikes. Charge only the excess tail.
            let tail = a.tail() + b.tail() + (c.tail() - 12 * jitter).max(0);
            a.median + b.median + cloud + extra_penalty + tail / 4
        };
        Self {
            samples,
            lanes,
            score,
            extra_penalty,
        }
    }

    // A diagnostic score is useful even for a partly working connection.
    // It must never by itself authorize a switch.
    pub fn critical_ok(&self) -> bool {
        self.score >= 0
            && self.samples[..6]
                .iter()
                .flatten()
                .all(|&v| (0..=super::PROBE_LIMIT).contains(&v))
    }

    pub fn qualified(&self, n: usize) -> bool {
        self.critical_ok()
            && self.samples[0].len() == n
            && self.samples[3..6].iter().all(|v| !v.is_empty())
    }

    pub fn https_latency(&self) -> i32 {
        self.lanes[0].median.max(self.lanes[1].median)
    }

    pub fn quality(&self) -> i32 {
        if self.samples[0].is_empty() {
            -1
        } else if self.score < 0 {
            0
        } else {
            (500000.0 / (5000.0 + self.score as f64)).round() as i32
        }
    }

    pub fn grade(&self) -> &'static str {
        let [a, b, c] = &self.lanes;
        let m = self.https_latency();
        if self.samples[0].is_empty() {
            "Ожидание"
        } else if self.score < 0 {
            "Есть сбои"
        } else if self.extra_penalty != 0 {
            "Сбои сервисов"
        } else if self.samples[2].contains(&-1) {
            "Сбои Cloudflare"
        } else if c.jitter > 40 {
            "Cloudflare · высокий джиттер"
        } else if c.median > 200 {
            "Cloudflare · высокая задержка"
        } else if m >= 600 {
            "Медленный HTTPS"
        } else if a.spread.max(b.spread) > 500 {
            "Большой разброс"
        } else if m <= 400 {
            "Быстро"
        } else {
            "Нормально"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gaps_ties_and_long_history() {
        let a = LaneStats::new(&[2, 3, 7, -1, 100]);
        assert_eq!(
            (a.median, a.p95, a.spread, a.jitter, a.good),
            (5, 100, 98, 2, 4)
        );
        assert_eq!(LaneStats::new(&[1, 2, 8]).jitter, 4);
        let b = LaneStats::new(&[10, -1, 110]);
        assert_eq!((b.spread, b.jitter), (100, -1));
        assert_eq!(LaneStats::new(&[-1, 0, -1]).spread, -1);
        assert_eq!(LaneStats::new(&[-1, -1]).p95, -1);
        let long = (1..=42).rev().collect::<Vec<_>>();
        let c = LaneStats::new(&long);
        assert_eq!((c.median, c.p95, c.jitter, c.spread), (21, 40, 1, 41));
    }

    #[test]
    fn malformed_in_memory_series_cannot_overflow_the_score() {
        for (n, v) in [(3, i32::MAX), (3, i32::MIN), (21, 123)] {
            let s: Series = std::array::from_fn(|_| vec![v; n]);
            let stats = ProfileStats::new(&s);
            assert_eq!(stats.score, -1);
            assert!(!stats.qualified(n));
        }
    }

    #[test]
    fn updated_measurements_are_scored_independently() {
        let mut s = Series::default();
        for v in &mut s[..3] {
            *v = vec![100; 10]
        }
        let base = ProfileStats::new(&s);
        assert_eq!(
            (base.score, base.grade(), base.quality()),
            (400, "Быстро", 93)
        );
        s[3].push(-1);
        let extra = ProfileStats::new(&s);
        assert_eq!((extra.score, extra.grade()), (1600, "Сбои сервисов"));
        s[1][2] = -1;
        let broken = ProfileStats::new(&s);
        assert_eq!(
            (broken.score, broken.grade(), broken.quality()),
            (-1, "Есть сбои", 0)
        );
        s[1][2] = 100;
        s[3].clear();
        s[2].fill(-1);
        let cloud = ProfileStats::new(&s);
        assert_eq!((cloud.score, cloud.grade()), (12200, "Сбои Cloudflare"));
    }
}
