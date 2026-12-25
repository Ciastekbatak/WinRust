//! CPU time, memory and I/O of every process from one kernel snapshot. No process is opened for it, so without administrator
//! rights the numbers of services, the antivirus and "Memory Compression" are there too (opening those is refused, and they
//! were shown as 0). Memory is the private working set, as in Windows' Task Manager: shared pages are not counted again for
//! every process of a browser.
use std::{collections::HashMap, ffi::c_void, time::Instant};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Usage {
    pub cpu: f32,    // % of all processors
    pub mem: u64,    // private working set, bytes
    pub commit: u64, // private bytes
    pub disk: f64,   // bytes/s read and written
}

/// Counters of one process since its start.
#[derive(Clone, Copy, Default)]
struct Raw {
    created: i64,
    cpu: u64, // 100 ns
    io: u64,
    mem: u64,
    commit: u64,
}

/// What the readings remember between ticks.
#[derive(Default)]
pub(super) struct Usages {
    buf: Vec<u64>, // u64: the records hold pointers and 64-bit counters
    prev: Option<(Instant, HashMap<u32, Raw>)>,
    last: HashMap<u32, Usage>,
}

/// Closer readings (F5 held down) keep the previous numbers: process times move in steps of 1/64 s.
const MIN_SECS: f64 = 0.2;

impl Usages {
    /// `cpus` is the number of logical processors.
    pub(super) fn read(&mut self, cpus: usize) -> HashMap<u32, Usage> {
        let secs = self.prev.as_ref().map(|p| p.0.elapsed().as_secs_f64());
        if secs.is_none_or(|s| s >= MIN_SECS) {
            if let Some((at, now)) = snapshot(&mut self.buf) {
                self.last = match &self.prev {
                    Some((before, old)) => rates(old, &now, (at - *before).as_secs_f64(), cpus),
                    None => rates(&HashMap::new(), &now, crate::perf::uptime_secs() as f64, cpus), // the average since the start of Windows
                };
                self.prev = Some((at, now));
            }
        }
        self.last.clone()
    }
}

/// A process that was not there before, or got the PID of one that ended, did all its work within this interval.
fn rates(old: &HashMap<u32, Raw>, now: &HashMap<u32, Raw>, secs: f64, cpus: usize) -> HashMap<u32, Usage> {
    let secs = secs.max(0.001);
    now.iter()
        .map(|(&pid, n)| {
            let o = old.get(&pid).filter(|o| o.created == n.created).copied().unwrap_or_default();
            let cpu = n.cpu.saturating_sub(o.cpu) as f64 / 1e7 / (secs * cpus.max(1) as f64) * 100.0;
            (pid, Usage { cpu: cpu.min(100.0) as f32, mem: n.mem, commit: n.commit, disk: n.io.saturating_sub(o.io) as f64 / secs })
        })
        .collect()
}

/// SYSTEM_PROCESS_INFORMATION without its thread records. The public headers leave most of it out; these fields have been the
/// same since Windows Vista.
#[repr(C)]
struct Record {
    next: u32, // offset of the next record, 0 in the last one
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    threads_peak: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name_len: [u16; 2],
    name: *const u16,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    key: usize,
    virtual_size: [usize; 2],
    page_faults: u32,
    working_set: [usize; 2],
    pools: [usize; 4],
    pagefile: [usize; 2],
    private_bytes: usize,
    operations: [i64; 3],
    read_bytes: i64,
    written_bytes: i64,
    other_bytes: i64,
}

fn snapshot(buf: &mut Vec<u64>) -> Option<(Instant, HashMap<u32, Raw>)> {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    }
    const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
    for _ in 0..5 {
        let (at, mut need) = (Instant::now(), 0u32);
        let st = unsafe { NtQuerySystemInformation(5 /*SystemProcessInformation*/, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut need) };
        if st >= 0 {
            return Some((at, parse(buf)));
        }
        if st != LENGTH_MISMATCH {
            return None;
        }
        *buf = vec![0; need as usize / 8 + 8192]; // 64 KB to spare: processes and threads start in the meantime
    }
    None
}

/// `buf` holds records as the kernel wrote them, one after another.
fn parse(buf: &[u64]) -> HashMap<u32, Raw> {
    let (mut out, mut at) = (HashMap::new(), 0usize);
    while at + size_of::<Record>() <= size_of_val(buf) {
        let r = unsafe { &*buf.as_ptr().cast::<u8>().add(at).cast::<Record>() };
        // PID 0 is the idle time of the processors, not work
        if r.pid != 0 {
            let (cpu, io) = (r.user + r.kernel, r.read_bytes + r.written_bytes);
            out.insert(r.pid as u32, Raw { created: r.created, cpu: cpu as u64, io: io as u64, mem: r.private_working_set as u64, commit: r.private_bytes as u64 });
        }
        if r.next == 0 {
            break;
        }
        at += r.next as usize;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(created: i64, cpu_secs: f64, io: u64) -> Raw {
        Raw { created, cpu: (cpu_secs * 1e7) as u64, io, mem: 7, commit: 9 }
    }

    #[test]
    fn rates_are_over_the_real_interval() {
        let old = HashMap::from([(1, raw(10, 100.0, 1000))]);
        let now = HashMap::from([(1, raw(10, 102.0, 5000))]);
        // 2 s of work in 1 s on 4 processors, then the same work spread over a minute (paused, then F5)
        assert_eq!(rates(&old, &now, 1.0, 4)[&1], Usage { cpu: 50.0, mem: 7, commit: 9, disk: 4000.0 });
        assert_eq!(rates(&old, &now, 60.0, 4)[&1].disk, 4000.0 / 60.0);
    }

    #[test]
    fn a_reused_pid_does_not_inherit_the_old_counters() {
        let old = HashMap::from([(1, raw(10, 100.0, 9000)), (2, raw(10, 1.0, 1))]);
        let now = HashMap::from([(1, raw(20, 1.0, 500)), (3, raw(20, 0.5, 300))]);
        let r = rates(&old, &now, 1.0, 2);
        assert_eq!((r[&1].cpu, r[&1].disk), (50.0, 500.0));
        assert_eq!((r[&3].cpu, r[&3].disk), (25.0, 300.0)); // started within the interval
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn processes_that_cannot_be_opened_have_numbers_too() {
        let me = std::process::id();
        let mut u = Usages::default();
        u.read(1);
        let before = u.prev.as_ref().unwrap().1[&me];
        let block = std::hint::black_box(vec![1u8; 32 << 20]);
        let all = snapshot(&mut u.buf).unwrap().1;
        assert!(all[&me].mem >= before.mem + (24 << 20), "{} -> {}", before.mem, all[&me].mem);
        assert!(all[&me].commit >= before.commit + (24 << 20));
        assert!(!all.contains_key(&0));
        drop(block);
        let csrss = sysinfo_pid("csrss.exe"); // a protected process: refused even to an administrator without SeDebugPrivilege
        assert!(all[&csrss].commit > 0 && all[&csrss].cpu > 0);
    }

    fn sysinfo_pid(name: &str) -> u32 {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let mut s = System::new().unwrap();
        s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        s.processes().values().find(|p| p.name().eq_ignore_ascii_case(name)).unwrap().pid().as_u32()
    }
}
