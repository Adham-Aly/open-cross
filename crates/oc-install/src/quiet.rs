//! Is a silent installer still doing something?

use oc_model::EngineProcess;
use oc_proc::Usage;
use std::time::Duration;

/// How often to look.
const INTERVAL: Duration = Duration::from_secs(5);
/// From when on to tell.
const PATIENCE: u32 = 10;
/// Waiting programs also use a little: more than this share of one core counts as work.
const WORKING: f64 = 0.02;

pub(crate) struct Quiet {
    active: Duration,
    looked: Duration,
    pids: Vec<i32>,
    usage: Usage,
    told: u32,
}

impl Quiet {
    pub fn new(now: Duration) -> Self {
        Self {
            active: now,
            looked: now,
            pids: Vec::new(),
            usage: Usage {
                cpu_ns: 0,
                disk_bytes: 0,
            },
            told: 0,
        }
    }

    pub fn is_due(&self, now: Duration) -> bool {
        now.saturating_sub(self.looked) >= INTERVAL
    }

    /// Takes a look at the tree's processes. Returns the minutes without activity when there is something new to tell:
    /// 10, 11 and so on, and 0 when work went on after that.
    pub fn look(&mut self, now: Duration, processes: &[EngineProcess], usage: impl Fn(&[i32]) -> Usage) -> Option<u32> {
        let pids: Vec<i32> = processes.iter().filter(|p| !p.system).map(|p| p.pid).collect();
        let new = usage(&pids);
        let time = now.saturating_sub(self.looked).as_nanos() as f64;
        // The sums shrink when a process ends; then the list has changed as well.
        let cpu = new.cpu_ns.abs_diff(self.usage.cpu_ns) as f64;
        if pids != self.pids || new.disk_bytes != self.usage.disk_bytes || cpu > time * WORKING {
            self.active = now;
        }
        (self.looked, self.pids, self.usage) = (now, pids, new);

        let minutes = (now.saturating_sub(self.active).as_secs() / 60)
            .try_into()
            .unwrap_or(u32::MAX);
        let minutes = if minutes < PATIENCE { 0 } else { minutes };
        let news = minutes != self.told;
        self.told = minutes;
        news.then_some(minutes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_quiet_minutes() {
        let process = |pid, system| EngineProcess {
            pid,
            start: 0,
            image: String::new(),
            system,
        };
        let one = [process(1, false), process(9, true)];
        let mut q = Quiet::new(Duration::ZERO);
        let mut second = 0;
        let mut told = Vec::new();
        let mut go = |seconds: u64, processes: &[EngineProcess], cpu_ms_per_second: u64, told: &mut Vec<(u64, u32)>| {
            for _ in 0..seconds {
                second += 1;
                let now = Duration::from_secs(second);
                if q.is_due(now) {
                    let usage = |pids: &[i32]| {
                        assert!(!pids.contains(&9));
                        Usage {
                            cpu_ns: second * cpu_ms_per_second * 1_000_000,
                            disk_bytes: 0,
                        }
                    };
                    told.extend(q.look(now, processes, usage).map(|m| (second, m)));
                }
            }
        };
        go(605, &one, 8, &mut told);
        assert_eq!(told, [(605, 10)]);
        go(60, &one, 8, &mut told);
        assert_eq!(told[1..], [(665, 11)]);
        // A new process is activity, and so is processor time.
        go(5, &[process(1, false), process(2, false)], 8, &mut told);
        assert_eq!(told[2..], [(670, 0)]);
        go(1200, &one, 50, &mut told);
        assert_eq!(told.len(), 3);
    }
}
