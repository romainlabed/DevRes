//! CPU load: rates from cumulated counters (WSL, Docker), and apps that burn CPU with no window.

use serde::Serialize;
use std::collections::HashMap;
use std::time::Instant;

/// Turns cumulated CPU seconds into a load, between two refreshes. Keys not seen in a refresh are forgotten.
#[derive(Default)]
pub struct Rates {
    prev: HashMap<String, (f64, Instant)>,
    next: HashMap<String, (f64, Instant)>,
}

impl Rates {
    /// Cores in use since the previous refresh; None the first time, or when the counter went back (restart).
    pub fn cores(&mut self, key: String, counter: f64, now: Instant) -> Option<f64> {
        let r = self.prev.get(&key).and_then(|(c, t)| {
            let dt = now.duration_since(*t).as_secs_f64();
            (counter >= *c && dt > 0.2).then(|| (counter - c) / dt)
        });
        self.next.insert(key, (counter, now));
        r
    }

    /// End of a refresh.
    pub fn turn(&mut self) {
        self.prev = std::mem::take(&mut self.next);
    }
}

pub fn threads() -> f64 {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64
}

struct Busy {
    since: i64,
    last: i64,
    /// % × seconds
    sum: f64,
}

#[derive(Serialize, Clone)]
pub struct Hog {
    pub name: String,
    /// average % of the machine since it became busy
    pub cpu: f64,
    pub secs: i64,
    pub mem: u64,
}

/// Follows apps without a window that stay busy.
#[derive(Default)]
pub struct Watch(HashMap<String, Busy>);

impl Watch {
    /// `apps`: (name, cpu %, bytes) of the apps in the background now. An app counts as long as it stays above half
    /// the threshold, and is reported when its average passes the threshold over `min_secs`.
    pub fn update(&mut self, apps: &[(String, f64, u64)], pct: f64, min_secs: i64, now: i64) -> Vec<Hog> {
        self.0.retain(|n, b| now - b.last <= 900 && apps.iter().any(|a| a.0 == *n && a.1 >= pct / 2.0));
        let mut out = Vec::new();
        for (name, cpu, mem) in apps.iter().filter(|a| a.1 >= pct / 2.0) {
            let b = self.0.entry(name.clone()).or_insert(Busy { since: now, last: now, sum: 0.0 });
            b.sum += cpu * (now - b.last) as f64;
            b.last = now;
            let secs = now - b.since;
            if secs >= min_secs.max(1) && b.sum / secs as f64 >= pct {
                out.push(Hog { name: name.clone(), cpu: b.sum / secs as f64, secs, mem: *mem });
            }
        }
        out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rates_need_two_reads_and_survive_restarts() {
        let mut r = Rates::default();
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        assert_eq!(r.cores("a".into(), 10.0, at(0)), None);
        r.turn();
        assert_eq!(r.cores("a".into(), 14.0, at(2)), Some(2.0));
        r.turn();
        assert_eq!(r.cores("a".into(), 1.0, at(4)), None); // restarted
        r.turn();
        assert_eq!(r.cores("a".into(), 2.0, at(6)), Some(0.5));
        r.turn();
        r.turn(); // not seen during one refresh
        assert_eq!(r.cores("a".into(), 9.0, at(8)), None);
    }

    #[test]
    fn hogs_need_time_and_load() {
        let mut w = Watch::default();
        let app = |cpu: f64| vec![("miner".to_string(), cpu, 1u64), ("quiet".to_string(), 0.5, 1)];
        for t in (0..600).step_by(30) {
            assert!(w.update(&app(8.0), 5.0, 600, t).is_empty());
        }
        let h = w.update(&app(3.0), 5.0, 600, 600); // a dip above half the threshold does not reset
        assert_eq!((h.len(), h[0].name.as_str(), h[0].secs), (1, "miner", 600));
        assert!(w.update(&app(1.0), 5.0, 600, 630).is_empty()); // back to calm
        assert!(w.update(&app(8.0), 5.0, 600, 660).is_empty()); // starts over
        assert!(w.update(&app(8.0), 5.0, 600, 9000).is_empty()); // PC asleep: starts over
    }
}
