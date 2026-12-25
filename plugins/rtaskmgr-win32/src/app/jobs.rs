//! Actions that wait for Windows or for another program (ending processes, services, startup tasks) run on a thread of
//! their own: on the window's thread the list, the scrolling and the typing stood still until they were over.
use crate::startup;
use std::sync::{Mutex, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}};
use super::*;

/// Posted to the window when an action is over.
pub const JOB_DONE: u32 = WM_APP + 0x52;

static DONE: Mutex<Vec<Done>> = Mutex::new(vec![]);
/// The reading that ran when an action ended may be older than the action: read once more after it.
static AGAIN: AtomicBool = AtomicBool::new(false);
/// How often the startup list was changed from here, and whether it is being read.
static CHANGES: AtomicU32 = AtomicU32::new(0);
static READING: AtomicBool = AtomicBool::new(false);

/// What the background leaves for the window: the message of an action, and the startup list if it was read.
pub(super) struct Done {
    msg: Option<String>,
    startup: Option<Vec<startup::Item>>,
}

impl From<String> for Done {
    fn from(msg: String) -> Done {
        Done { msg: Some(msg), startup: None }
    }
}

/// The end of an action on a startup entry: its message with the new list.
pub(super) fn startup_changed(msg: String) -> Done {
    CHANGES.fetch_add(1, Relaxed);
    Done { msg: Some(msg), startup: Some(startup::list()) }
}

/// Reads the startup list. None: it was changed meanwhile, so what was read may still show the old state.
fn unless_changed<T>(changes: &AtomicU32, read: impl FnOnce() -> T) -> Option<T> {
    let before = changes.load(Relaxed);
    let list = read();
    (changes.load(Relaxed) == before).then_some(list)
}

impl App {
    /// Runs `work` in the background; its message is shown and the lists are read again when it is over.
    pub(super) fn job<D: Into<Done>>(&self, work: impl FnOnce() -> D + Send + 'static) {
        let hwnd = self.win.handle.hwnd().map_or(0, |h| h as usize);
        std::thread::spawn(move || {
            let done = work().into();
            DONE.lock().unwrap().push(done);
            unsafe { PostMessageW(hwnd as _, JOB_DONE, 0, 0) };
        });
    }

    /// The startup list comes from the registry, the task files and the services: 0.1 s and more, too long for the window's thread.
    pub(super) fn read_startup(&self) {
        if !READING.swap(true, Relaxed) {
            self.job(|| {
                let startup = unless_changed(&CHANGES, startup::list);
                READING.store(false, Relaxed);
                Done { msg: None, startup }
            });
        }
    }

    pub fn on_jobs_done(&self) {
        let done = std::mem::take(&mut *DONE.lock().unwrap());
        if done.is_empty() {
            return; // two actions ended together: the first message took both
        }
        let mut msgs = vec![];
        for d in done {
            if let Some(list) = d.startup {
                self.data.borrow_mut().startup = list;
            }
            msgs.extend(d.msg);
        }
        self.rebuild();
        self.invalidate();
        if msgs.is_empty() {
            return;
        }
        self.toast(&msgs.join("; "));
        AGAIN.store(self.gathering.get(), Relaxed);
        self.tick();
    }

    /// After a reading: was another one asked for while it ran?
    pub(super) fn read_again(&self) {
        if AGAIN.swap(false, Relaxed) {
            self.tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_read_while_an_entry_was_switched_is_dropped() {
        let changes = AtomicU32::new(3);
        assert_eq!(unless_changed(&changes, || "list"), Some("list"));
        assert_eq!(unless_changed(&changes, || { changes.fetch_add(1, Relaxed); "old state" }), None);
        assert_eq!(unless_changed(&changes, || "new state"), Some("new state"));
    }
}
