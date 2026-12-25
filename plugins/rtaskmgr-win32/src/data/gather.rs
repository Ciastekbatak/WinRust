//! Медленная часть такта: опрос процессов, сети и счётчиков PDH, 15–45 мс (замер на этом ПК). В окне она идёт в своём
//! потоке, иначе прокрутка и наведение замирали бы на каждом такте; `Data::apply` забирает готовое.
use super::{Data, slow::{Slow, SlowSample}, usage::{Usage, Usages}, warm};
use crate::{net, perf};
use std::{collections::HashMap, sync::{Arc, Mutex, MutexGuard}, time::Instant};
use sysinfo::{MemoryRefreshKind, Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Опрашиваемые источники. Замок занят, пока идёт опрос.
pub struct Sources {
    pub sys: System,
    pub(super) nets: Networks,
    pub(super) perf: Option<perf::Perf>,
    pub(super) prev: Instant,
    pub(super) slow: Slow,
    pub(super) usages: Usages,
}

/// Что дал опрос, кроме того, что осталось в `Sources`.
pub struct Gathered {
    pub(super) dt: f64,
    /// Seconds since the last reading, however long ago it was: what its bytes are divided by.
    pub(super) span: f64,
    /// Bytes/s by PID, empty without the ETW session.
    pub(super) net: HashMap<u32, f64>,
    pub(super) meminfo: perf::MemInfo,
    pub(super) sample: perf::Sample,
    pub(super) slow: SlowSample,
    /// By PID.
    pub(super) usage: HashMap<u32, Usage>,
}

pub(super) fn lock(src: &Mutex<Sources>) -> MutexGuard<'_, Sources> {
    src.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn gather(src: &Mutex<Sources>) -> Gathered {
    let s = &mut *lock(src);
    let span = s.prev.elapsed().as_secs_f64().max(0.3);
    let dt = span.min(5.0); // for rules and history a pause or a night's sleep is no load
    let net = net::drain().into_iter().map(|(pid, (rx, tx))| (pid, (rx + tx) as f64 / span)).collect();
    s.prev = Instant::now();
    s.sys.refresh_cpu_usage();
    s.sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram()); // the page file comes with `mem_info`, which is slow
    // names, parents, paths; what the processes use comes from `usages`
    let kind = ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet).with_cmd(UpdateKind::OnlyIfNotSet);
    s.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    s.nets.refresh(true);
    let meminfo = perf::mem_info();
    Gathered { dt, span, net, meminfo, sample: s.perf.as_mut().map(|p| p.sample()).unwrap_or_default(), slow: s.slow.read(dt, &s.sys), usage: s.usages.read(s.sys.cpus().len()) }
}

impl Data {
    /// Источники для опроса в другом потоке.
    pub fn sources(&mut self) -> Arc<Mutex<Sources>> {
        self.take_warm();
        let temps = self.want_gpu_temp || self.cfg.gpu_temp_always;
        let of = self.gpus.iter().filter(|_| temps).map(|g| (g.adapter.luid, g.adapter.vendor)).collect();
        self.src().slow.temps_of = of;
        self.src.clone()
    }

    /// Процессы и память из последнего опроса; ждёт, если опрос как раз идёт.
    pub fn src(&self) -> MutexGuard<'_, Sources> {
        lock(&self.src)
    }

    /// Один такт целиком в этом потоке: первый такт окна (до показа ждать некого) и тесты.
    pub fn refresh(&mut self) -> Vec<String> {
        let g = gather(&self.sources());
        self.apply(g)
    }

    /// Забирает готовое из фоновой подготовки запуска (#1790): адаптеры и счётчики PDH. Не блокирует:
    /// пока поток не кончил, `gpus` пуст и `perf` нет — первый такт это переживает.
    fn take_warm(&mut self) {
        let Some(rx) = self.warm.take() else { return };
        match warm::poll(&rx) {
            warm::Ready::Pending => self.warm = Some(rx),
            warm::Ready::Done((g, p)) => {
                self.gpus = g;
                self.src().perf = p;
            }
            warm::Ready::Failed => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn bytes_after_a_pause_are_spread_over_all_of_it() {
        let mut d = Data::new(crate::store::Settings::default());
        d.refresh();
        d.src().prev = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
        let g = gather(&d.sources());
        assert!(g.span >= 60.0, "{}", g.span);
        assert_eq!(g.dt, 5.0); // rules and history count at most this
    }

    #[test]
    fn memory_totals_come_with_the_reading() {
        let mut d = Data::new(crate::store::Settings::default());
        let g = gather(&d.sources());
        assert!(g.meminfo.processes > 10 && g.meminfo.commit_total > 0);
        let m = g.meminfo;
        d.apply(g); // takes them over: asking for them takes tens of milliseconds, too long for the window's thread
        assert_eq!((d.meminfo.processes, d.meminfo.commit_total), (m.processes, m.commit_total));
        assert!(d.mem_used > 0 && d.mem_used < d.mem_total);
    }
}
