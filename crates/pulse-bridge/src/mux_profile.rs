//! Opt-in, host-only per-page measurements. No USB, sensor or network I/O.
//! CPU uses the process CPU clock, not a lifetime-average ps percentage.
//! RSS is sampled at window boundaries, not a claimed peak.

use std::{fs, time::Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub imu: u32,
    pub system: u32,
    pub received: u32,
    pub connects: u32,
    pub rejected: u32,
}

impl Counters {
    fn delta(self, start: Self) -> Self {
        Self {
            imu: self.imu.saturating_sub(start.imu),
            system: self.system.saturating_sub(start.system),
            received: self.received.saturating_sub(start.received),
            connects: self.connects.saturating_sub(start.connects),
            rejected: self.rejected.saturating_sub(start.rejected),
        }
    }
}

fn cpu_ns() -> Option<u64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) } != 0 {
        return None;
    }
    if ts.tv_sec < 0 || !(0..1_000_000_000).contains(&ts.tv_nsec) {
        return None;
    }
    (ts.tv_sec as u64)
        .checked_mul(1_000_000_000)?
        .checked_add(ts.tv_nsec as u64)
}

fn parse_rss_kib(status: &str) -> Option<u64> {
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let mut fields = line.split_whitespace();
    if fields.next()? != "VmRSS:" {
        return None;
    }
    let value = fields.next()?.parse().ok()?;
    if fields.next()? != "kB" || fields.next().is_some() {
        return None;
    }
    Some(value)
}

fn rss_kib() -> Option<u64> {
    parse_rss_kib(&fs::read_to_string("/proc/self/status").ok()?)
}

struct Snapshot {
    wall: Instant,
    cpu: u64,
    rss: u64,
    counts: Counters,
}

impl Snapshot {
    fn read(counts: Counters) -> Option<Self> {
        let rss = rss_kib()?;
        Some(Self {
            wall: Instant::now(),
            cpu: cpu_ns()?,
            rss,
            counts,
        })
    }
}

pub struct Profile {
    enabled: bool,
    window: Option<(u8, Snapshot)>,
}

impl Profile {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            window: None,
        }
    }

    // Called at accepted page-lease transitions and normal session end only.
    // The disabled path does not touch /proc or read a process CPU clock.
    pub fn transition(&mut self, next: Option<u8>, counts: Counters) {
        if !self.enabled {
            return;
        }
        let Some(end) = Snapshot::read(counts) else {
            self.window = None;
            eprintln!("PULSE PERF unavailable: process measurement failed");
            return;
        };
        if let Some((page, start)) = self.window.take() {
            let wall_ms = end.wall.duration_since(start.wall).as_millis();
            let cpu_delta = end.cpu.checked_sub(start.cpu);
            if let Some(cpu) = cpu_delta {
                let wall_ns = end.wall.duration_since(start.wall).as_nanos();
                let delta = counts.delta(start.counts);
                if wall_ns != 0 {
                    let percent = 100.0 * cpu as f64 / wall_ns as f64;
                    println!(
                        "PULSE PERF page=K{} wall_ms={} cpu_ms={:.3} cpu_pct_one_core={:.3} rss_kib_start={} rss_kib_end={} imu={} sys={} ws_received={} ws_connects={} rejected={}",
                        page + 1, wall_ms, cpu as f64 / 1_000_000.0, percent,
                        start.rss, end.rss, delta.imu, delta.system, delta.received,
                        delta.connects, delta.rejected,
                    );
                }
            } else {
                eprintln!("PULSE PERF unavailable: process CPU clock regressed");
            }
        }
        if let Some(page) = next {
            // Read a new start after reporting the old window, so printing
            // and transition bookkeeping are not assigned to the next page.
            if let Some(start) = Snapshot::read(counts) {
                println!("PULSE PERF BEGIN page=K{}", page + 1);
                self.window = Some((page, start));
            } else {
                eprintln!("PULSE PERF unavailable: page start measurement failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_is_current_resident_memory_in_kib() {
        assert_eq!(
            parse_rss_kib("VmSize: 9000 kB\nVmRSS:\t3864 kB\n"),
            Some(3864)
        );
        assert_eq!(parse_rss_kib("VmRSS: 42 MB\n"), None);
        assert_eq!(parse_rss_kib("VmSize: 42 kB\n"), None);
    }

    #[test]
    fn deltas_are_per_window_and_disabled_profile_has_no_window() {
        let start = Counters {
            imu: 20,
            system: 7,
            received: 40,
            connects: 2,
            rejected: 0,
        };
        let end = Counters {
            imu: 32,
            received: 60,
            ..start
        };
        assert_eq!(
            end.delta(start),
            Counters {
                imu: 12,
                received: 20,
                ..Counters::default()
            }
        );
        let mut profile = Profile::new(false);
        profile.transition(Some(2), end);
        assert!(profile.window.is_none());
    }

    #[test]
    fn process_cpu_clock_is_available_on_linux() {
        let first = cpu_ns().unwrap();
        assert!(cpu_ns().unwrap() >= first);
    }
}
