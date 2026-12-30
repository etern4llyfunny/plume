//! Linux counters. No GTK objects cross the worker thread boundary.

use rustix::process::{self, Pid, PidfdFlags, Signal};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::{fs, io, io::Read, time::Instant};

#[derive(Clone, Copy, Debug)]
struct Cpu {
    total: u64,
    idle: u64,
    cores: usize,
}

impl Cpu {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut fields = lines.next()?.split_ascii_whitespace();
        if fields.next()? != "cpu" {
            return None;
        }
        // Guest ticks are already included in user and nice.
        let mut ticks = [0_u64; 8];
        for (index, field) in ticks.iter_mut().enumerate() {
            match fields.next() {
                Some(s) => *field = s.parse().ok()?,
                None if index >= 4 => break,
                None => return None,
            }
        }
        let total = ticks.into_iter().try_fold(0_u64, u64::checked_add)?;
        let cores = lines
            .take_while(|line| line.starts_with("cpu"))
            .count()
            .max(1);
        Some(Self {
            total,
            idle: ticks[3] + ticks[4],
            cores,
        })
    }

    fn delta(self, previous: Option<Self>) -> Option<(u64, f64)> {
        let old = previous?;
        let elapsed = self.total.checked_sub(old.total).filter(|n| *n > 0)?;
        let idle = self.idle.saturating_sub(old.idle);
        let busy = elapsed.saturating_sub(idle);
        Some((elapsed, 100.0 * busy as f64 / elapsed as f64))
    }
}

pub struct Usage {
    pub used_gib: f64,
    pub total_gib: f64,
}

impl Usage {
    fn new(total: u64, free: u64, unit: u64) -> Option<Self> {
        let gib = unit as f64 / 1024.0_f64.powi(3);
        (total > 0 && unit > 0).then(|| Self {
            used_gib: total.saturating_sub(free) as f64 * gib,
            total_gib: total as f64 * gib,
        })
    }

    fn memory(text: &str) -> Option<Self> {
        let field = |key| {
            text.lines()
                .find_map(|line| line.strip_prefix(key))?
                .split_ascii_whitespace()
                .next()?
                .parse()
                .ok()
        };
        Self::new(field("MemTotal:")?, field("MemAvailable:")?, 1024)
    }

    pub fn percent(&self) -> f64 {
        100.0 * self.used_gib / self.total_gib
    }
}

#[derive(Debug)]
#[cfg_attr(test, derive(Default))]
pub struct Process {
    pub pid: i32,
    pub name: String,
    pub cpu: f64,
    pub mib: f64,
    pub can_end: bool,
    started: u64,
    ticks: u64,
}

impl Process {
    fn parse(bytes: &[u8], page_size: usize) -> Option<Self> {
        // comm is not escaped. It can contain spaces, ')' and non-UTF-8 bytes.
        let left = bytes.iter().position(|&b| b == b'(')?;
        let right = bytes.iter().rposition(|&b| b == b')')?;
        let pid = std::str::from_utf8(&bytes[..left])
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let name = String::from_utf8_lossy(bytes.get(left + 1..right)?)
            .replace(['\n', '\r', '\t', '\0'], " ");
        let mut fields = std::str::from_utf8(&bytes[right + 1..])
            .ok()?
            .split_ascii_whitespace();
        // Skip from state (3) to utime (14), stime (15), starttime (22), rss (24).
        let user: u64 = fields.nth(11)?.parse().ok()?;
        let system = fields.next()?.parse().ok()?;
        let started = fields.nth(6)?.parse().ok()?;
        let pages: i64 = fields.nth(1)?.parse().ok()?;
        Some(Self {
            pid,
            started,
            name,
            ticks: user.checked_add(system)?,
            cpu: 0.0,
            mib: pages.max(0) as f64 * page_size as f64 / (1024.0 * 1024.0),
            can_end: false,
        })
    }

    fn read(pid: i32) -> Option<Self> {
        let mut file = fs::File::open(format!("/proc/{pid}/stat")).ok()?;
        let mut bytes = Vec::with_capacity(512);
        file.read_to_end(&mut bytes).ok()?;
        let mut entry = Self::parse(&bytes, rustix::param::page_size())?;
        if entry.pid != pid {
            return None;
        }
        entry.can_end = pid > 1
            && pid != process::getpid().as_raw_pid()
            && file
                .metadata()
                .is_ok_and(|stat| stat.uid() == process::geteuid().as_raw());
        Some(entry)
    }

    pub fn identity(&self) -> (i32, u64) {
        (self.pid, self.started)
    }

    pub fn prepare_end(&self) -> io::Result<EndRequest> {
        if !self.can_end || self.pid <= 1 {
            return Err(io::Error::other("Этот процесс нельзя завершить."));
        }
        let pid = Pid::from_raw(self.pid).ok_or(io::ErrorKind::InvalidInput)?;
        let request = EndRequest {
            fd: process::pidfd_open(pid, PidfdFlags::empty())?,
            identity: self.identity(),
            name: self.name.clone(),
        };
        request.check()?;
        Ok(request)
    }
}

// Keep the descriptor across the confirmation dialog. Never fall back to kill(pid).
pub struct EndRequest {
    fd: OwnedFd,
    identity: (i32, u64),
    name: String,
}

impl EndRequest {
    fn check(&self) -> io::Result<()> {
        if Process::read(self.identity.0).is_some_and(|current| {
            current.can_end && current.identity() == self.identity && current.name == self.name
        }) {
            Ok(())
        } else {
            Err(io::Error::other("Процесс уже завершился или изменился."))
        }
    }

    pub fn confirm(self) -> io::Result<()> {
        self.check()?;
        process::pidfd_send_signal(self.fd, Signal::TERM)?;
        Ok(())
    }
}

pub struct Snapshot {
    pub time: Instant,
    pub cpu: Option<f64>,
    pub ram: Option<Usage>,
    pub disk: Option<Usage>,
    pub processes: Option<Vec<Process>>,
}

#[derive(Default)]
pub struct Sampler {
    previous: Option<Cpu>,
    ticks: HashMap<(i32, u64), u64>,
}

impl Sampler {
    fn update_processes(&mut self, rows: &mut [Process], cores: usize, elapsed: u64) {
        let mut next = HashMap::with_capacity(rows.len());
        for row in rows {
            if elapsed > 0
                && let Some(old) = self.ticks.get(&row.identity())
            {
                let delta = row.ticks.saturating_sub(*old);
                row.cpu = 100.0 * delta as f64 * cores as f64 / elapsed as f64;
            }
            next.insert(row.identity(), row.ticks);
        }
        self.ticks = next;
    }

    pub fn sample(&mut self) -> Option<Snapshot> {
        let time = Instant::now();
        let counters = Cpu::parse(&fs::read_to_string("/proc/stat").ok()?)?;
        let same_cores = self.previous.is_none_or(|p| p.cores == counters.cores);
        let change = counters.delta(self.previous.replace(counters));
        let ram = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| Usage::memory(&text));
        let disk = rustix::fs::statvfs("/")
            .ok()
            .and_then(|info| Usage::new(info.f_blocks, info.f_bfree, info.f_frsize));
        let processes = fs::read_dir("/proc").ok().map(|entries| {
            let mut rows: Vec<_> = entries
                .flatten()
                .filter_map(|entry| {
                    let pid = entry.file_name().to_str()?.parse().ok()?;
                    Process::read(pid)
                })
                .collect();
            let elapsed = if same_cores {
                change.map_or(0, |c| c.0)
            } else {
                0
            };
            self.update_processes(&mut rows, counters.cores, elapsed);
            rows
        });
        if processes.is_none() {
            self.ticks.clear();
        }
        Some(Snapshot {
            time,
            cpu: change.map(|c| c.1),
            ram,
            disk,
            processes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    #[test]
    fn cpu_deltas_exclude_guest_time_and_include_io_wait_in_idle() {
        let before = Cpu::parse("cpu 40 0 20 30 10 0 0 0 2 4\ncpu0 0\ncpu1 0\nintr 99").unwrap();
        let after = Cpu::parse("cpu 70 0 40 60 30 0 0 0 9 8").unwrap();
        assert_eq!(before.cores, 2);
        assert_eq!(after.delta(Some(before)), Some((100, 50.0)));
        assert_eq!(after.delta(None), None);
        assert_eq!(after.delta(Some(after)), None);
        assert_eq!(before.delta(Some(after)), None);
        assert!(Cpu::parse("cpu 1 2 3").is_none());
        assert!(Cpu::parse("cpu 1 2 invalid 3").is_none());
    }

    #[test]
    fn usage_handles_missing_and_inconsistent_counters() {
        let ram =
            Usage::memory("MemFree: 10 kB\nMemAvailable: 524288 kB\nMemTotal: 2097152 kB").unwrap();
        assert_eq!(ram.used_gib, 1.5);
        assert_eq!(ram.percent(), 75.0);
        assert!(Usage::memory("MemTotal: 123 kB").is_none());
        assert!(Usage::new(0, 0, 4096).is_none());
        assert_eq!(Usage::new(10, 11, 4096).unwrap().used_gib, 0.0);
        assert_eq!(Usage::new(524288, 262144, 4096).unwrap().used_gib, 1.0);
    }

    const STAT: &[u8] = b"77 (a ) b\tc\xff) R 1 2 3 4 5 6 7 8 9 10 40 2 0 0 0 0 0 0 900 555 256";

    #[test]
    fn process_fields_survive_parentheses_and_non_utf8() {
        let process = Process::parse(STAT, 4096).unwrap();
        assert_eq!(process.identity(), (77, 900));
        assert_eq!(process.name, "a ) b c�");
        assert_eq!(process.ticks, 42);
        assert_eq!(process.mib, 1.0);
        assert!(Process::parse(b"1 (truncated) R 1 2", 4096).is_none());
        assert!(Process::parse(b"123 ) (", 4096).is_none());
    }

    #[test]
    fn per_core_cpu_resets_on_pid_reuse() {
        let mut sampler = Sampler::default();
        let mut rows = [Process::parse(STAT, 4096).unwrap()];
        sampler.update_processes(&mut rows, 4, 0);
        assert_eq!(rows[0].cpu, 0.0);
        rows[0].ticks += 50;
        sampler.update_processes(&mut rows, 4, 100);
        assert_eq!(rows[0].cpu, 200.0);
        let mut reused = [Process::parse(STAT, 4096).unwrap()];
        reused[0].started += 1;
        reused[0].ticks = 1000;
        sampler.update_processes(&mut reused, 4, 100);
        assert_eq!(reused[0].cpu, 0.0);
        assert_eq!(sampler.ticks.len(), 1);
    }

    #[test]
    fn monitor_cannot_target_itself_or_init() {
        let own = Process::read(process::getpid().as_raw_pid()).unwrap();
        assert!(!own.can_end);
        assert!(own.prepare_end().is_err());
        if let Some(init) = Process::read(1) {
            assert!(!init.can_end);
            assert!(init.prepare_end().is_err());
        }
    }

    #[test]
    fn only_a_confirmed_matching_child_receives_sigterm() {
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        let mut entry = Process::read(child.id() as i32).unwrap();
        let original = entry.started;
        entry.started = original + 1;
        assert!(entry.prepare_end().is_err());
        entry.started = original;
        let mut stale = entry.prepare_end().unwrap();
        stale.name.push('!');
        assert!(stale.confirm().is_err());
        drop(entry.prepare_end().unwrap());
        assert!(child.try_wait().unwrap().is_none());
        let pending = entry.prepare_end().unwrap();
        entry.prepare_end().unwrap().confirm().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(Signal::TERM.as_raw()));
        assert!(pending.confirm().is_err());
    }
}
