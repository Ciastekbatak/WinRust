//! "End task" and "End process tree": the processes are ended through Win32 on a background thread. sysinfo's `kill` starts a
//! taskkill.exe for every process and waits for it, which froze the window for seconds on a browser's group.
use std::ptr::null_mut;
use winapi::{
    shared::{minwindef::FILETIME, winerror::ERROR_INVALID_PARAMETER},
    um::{
        errhandlingapi::GetLastError,
        handleapi::CloseHandle,
        processthreadsapi::{GetCurrentThread, GetProcessTimes, OpenProcess, OpenThreadToken, TerminateProcess},
        securitybaseapi::{AdjustTokenPrivileges, ImpersonateSelf},
        synchapi::WaitForSingleObject,
        winbase::LookupPrivilegeValueW,
        winnt::*,
    },
};
use super::{*, row_actions::{descendants, outcome, tree_parents}};

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Ended,
    /// Not there any more, or its PID belongs to another process by now.
    Gone,
    Refused,
}

impl App {
    /// `pids` hold no critical process. Asks first when more than one process is to end.
    pub(super) fn end_processes(&self, pids: &[u32], tree: bool) {
        // the start times from before the question: it can stay open for long, and Windows uses the PIDs of ended processes again
        let mut targets: Vec<(u32, u64)> = {
            let d = self.data.borrow();
            let src = d.src();
            let of = pids.iter().map(|&p| (p, started(&src.sys, p))).collect();
            drop(src);
            of
        };
        if (tree || pids.len() > 1) && !self.confirm(&tf!("Завершить процессов: {} (для дерева — вместе с потомками)?", "End {} processes (for a tree, together with their children)?", ja: "{} 個のプロセスを終了しますか (ツリーの場合は子プロセスも含む)?", pt: "Finalizar {} processos (no caso de árvore, junto com os filhos)?", zh: "结束 {} 个进程（若是进程树，将连同子进程一起结束）？", es: "¿Finalizar {} procesos (en un árbol, junto con sus procesos hijos)?", de: "{} Prozesse beenden (bei einer Struktur zusammen mit ihren untergeordneten Prozessen)?", fr: "Terminer {} processus (avec leurs enfants pour une arborescence) ?", tr: "{} işlem sonlandırılsın mı (ağaçsa alt işlemleriyle birlikte)?", tw: "確定要結束 {} 個處理程序（若為樹狀目錄，將連同子處理程序一併結束）？", uk: "Завершити процесів: {} (для дерева — разом із дочірніми)?", pids.len())) {
            return;
        }
        let d = self.data.borrow();
        if tree {
            let src = d.src();
            targets.retain(|&(p, was)| [0, was].contains(&started(&src.sys, p))); // or the children of a PID's new owner would end
            let parents = tree_parents(d.procs.iter().map(|p| (p.pid, p.ppid, p.name.as_str())), |p| started(&src.sys, p));
            let roots: Vec<u32> = targets.iter().map(|t| t.0).collect();
            targets.extend(descendants(&parents, &roots).into_iter().skip(roots.len()).map(|p| (p, started(&src.sys, p))));
        }
        let admin = d.is_admin;
        drop(d);
        self.job(move || {
            allow_system_processes();
            let ok = targets.iter().filter(|t| end(t.0, t.1) != End::Refused).count();
            if tree {
                tf!("Завершено {ok} из {} (с потомками)", "Ended {ok} of {} (with children)", ja: "{} 件中 {ok} 件を終了しました (子プロセス含む)", pt: "Finalizados {ok} de {} (com os filhos)", zh: "已结束 {ok} 个，共 {} 个（含子进程）", es: "Finalizados {ok} de {} (con sus hijos)", de: "{ok} von {} beendet (mit untergeordneten Prozessen)", fr: "{ok} sur {} terminés (avec les enfants)", tr: "{ok} / {} işlem sonlandırıldı (alt işlemleriyle)", tw: "已結束 {ok}/{} 個（含子處理程序）", uk: "Завершено {ok} із {} (із дочірніми)", targets.len())
            } else {
                outcome(t!("Завершение", "Ending", ja: "終了中", pt: "Finalizando", zh: "正在结束", es: "Finalizando", de: "Beenden", fr: "Arrêt en cours", tr: "Sonlandırılıyor", tw: "正在結束", uk: "Завершення"), ok, targets.len(), admin)
            }
        });
    }
}

/// When the process started, in seconds; 0 when that is not known.
fn started(sys: &sysinfo::System, pid: u32) -> u64 {
    sys.process(sysinfo::Pid::from_u32(pid)).map_or(0, |p| p.start_time())
}

/// Ends the process that has this PID and started then (`started` as above, 0 = any). Does not wait until it is gone.
fn end(pid: u32, started: u64) -> End {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return if GetLastError() == ERROR_INVALID_PARAMETER { End::Gone } else { End::Refused };
        }
        let end = if started != 0 && start_of(h).is_some_and(|s| s != started) {
            End::Gone
        } else if TerminateProcess(h, 1) != 0 {
            End::Ended
        } else if WaitForSingleObject(h, 0) == 0 {
            End::Gone // it ended by itself: "access denied" then only means that there is nothing left to end
        } else {
            End::Refused
        };
        CloseHandle(h);
        end
    }
}

/// Unix seconds, counted as sysinfo counts them.
unsafe fn start_of(h: HANDLE) -> Option<u64> {
    let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [created, exited, kernel, user] = &mut t;
    let ok = unsafe { GetProcessTimes(h, created, exited, kernel, user) } != 0;
    ok.then(|| ((u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)) / 10_000_000).saturating_sub(11_644_473_600))
}

/// An administrator may end the processes of SYSTEM only with the debug privilege on (taskkill turned it on for itself).
/// For this thread alone: the programs started from the task manager must not inherit it. Without the right nothing changes.
fn allow_system_processes() {
    unsafe {
        let mut token: HANDLE = null_mut();
        if ImpersonateSelf(SecurityImpersonation) == 0 || OpenThreadToken(GetCurrentThread(), TOKEN_ADJUST_PRIVILEGES, 1, &mut token) == 0 {
            return;
        }
        let mut on: TOKEN_PRIVILEGES = std::mem::zeroed();
        on.PrivilegeCount = 1;
        on.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        if LookupPrivilegeValueW(std::ptr::null(), wide("SeDebugPrivilege").as_ptr(), &mut on.Privileges[0].Luid) != 0 {
            AdjustTokenPrivileges(token, 0, &mut on, 0, null_mut(), null_mut());
        }
        CloseHandle(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::{io::AsRawHandle, process::CommandExt}, process::{Child, Command, Stdio}};

    struct TestChild(Child);
    impl Drop for TestChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Waits for its standard input until the test ends it.
    fn child() -> TestChild {
        TestChild(Command::new(std::env::var("ComSpec").unwrap()).args(["/d", "/q", "/k"]).creation_flags(0x0800_0000)
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
    }

    #[test]
    fn ends_only_the_process_that_was_chosen() {
        allow_system_processes(); // as in the window; must not get in the way without administrator rights
        let mut c = child();
        let (pid, start) = (c.0.id(), unsafe { start_of(c.0.as_raw_handle() as _) }.unwrap());
        assert_eq!(end(pid, start - 60), End::Gone, "the PID belongs to a process that started at another time");
        assert!(c.0.try_wait().unwrap().is_none(), "and that one keeps running");
        assert_eq!(end(pid, start), End::Ended);
        assert_eq!(c.0.wait().unwrap().code(), Some(1));
        assert_eq!(end(pid, start), End::Gone, "a second Delete on the same row is no missing right");
    }

    #[test]
    fn start_times_match_those_of_the_list() {
        let mut sys = sysinfo::System::new().unwrap();
        let me = sysinfo::Pid::from_u32(std::process::id());
        sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[me]), true);
        assert_eq!(Some(started(&sys, std::process::id())), unsafe { start_of(winapi::um::processthreadsapi::GetCurrentProcess()) });
    }

    /// cargo test --release -p rtaskmgr-win32 ending_speed -- --ignored --nocapture
    #[test]
    #[ignore = "measurement"]
    fn ending_speed() {
        const N: usize = 8;
        let (mut old, mut new): (Vec<TestChild>, Vec<TestChild>) = ((0..N).map(|_| child()).collect(), (0..N).map(|_| child()).collect());
        let mut sys = sysinfo::System::new().unwrap();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let t = Instant::now();
        assert!(old.iter().all(|c| sys.process(sysinfo::Pid::from_u32(c.0.id())).unwrap().kill()));
        let before = t.elapsed();
        let t = Instant::now();
        assert!(new.iter().all(|c| end(c.0.id(), started(&sys, c.0.id())) == End::Ended));
        println!("{N} processes: sysinfo kill {before:?}, end {:?}", t.elapsed());
        old.iter_mut().chain(&mut new).for_each(|c| { c.0.wait().unwrap(); });
        for _ in 0..3 {
            let t = Instant::now();
            println!("startup list: {} entries in {:?}", crate::startup::list().len(), t.elapsed());
        }
    }
}
