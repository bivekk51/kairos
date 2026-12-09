//! The lean timer: a thread blocked on a condvar until the earliest deadline,
//! then it fires the UI `Waker` once and blocks again. No ticking, no polling —
//! at rest this thread consumes no CPU at all. All scheduling *decisions* live
//! in `alert::tick`; this thread only knows how to sleep until a unix time.

use crate::model::now_unix;
use std::sync::{Arc, Condvar, Mutex};
use std::task::Waker;
use std::time::Duration;

struct SchedInner {
    /// Sorted ascending unix-second deadlines.
    deadlines: Vec<i64>,
    shutdown: bool,
}

pub struct SchedShared {
    inner: Mutex<SchedInner>,
    cv: Condvar,
}

impl SchedShared {
    pub fn new() -> Arc<Self> {
        Arc::new(SchedShared {
            inner: Mutex::new(SchedInner { deadlines: Vec::new(), shutdown: false }),
            cv: Condvar::new(),
        })
    }

    /// Replace the deadline set (the UI re-arms after every state change).
    pub fn arm(&self, mut deadlines: Vec<i64>) {
        deadlines.sort_unstable();
        deadlines.dedup();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.deadlines = deadlines;
        self.cv.notify_all();
    }

    pub fn shutdown(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.shutdown = true;
        self.cv.notify_all();
    }

    /// Spawn the timer thread. It removes due deadlines before waking the UI,
    /// so a slow UI can never cause a busy wake loop.
    pub fn spawn(self: &Arc<Self>, waker: Waker) -> std::thread::JoinHandle<()> {
        let shared = self.clone();
        std::thread::spawn(move || loop {
            enum Step {
                Shutdown,
                Wait,
                Due,
            }
            let step = {
                let mut g = shared.inner.lock().unwrap_or_else(|e| e.into_inner());
                if g.shutdown {
                    Step::Shutdown
                } else if g.deadlines.is_empty() {
                    let _g = shared.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                    Step::Wait
                } else {
                    let now = now_unix();
                    let due_at = g.deadlines[0];
                    if due_at <= now {
                        g.deadlines.retain(|d| *d > now);
                        Step::Due
                    } else {
                        let wait = Duration::from_secs((due_at - now) as u64).max(Duration::from_millis(1));
                        let (g2, _) = shared
                            .cv
                            .wait_timeout(g, wait)
                            .unwrap_or_else(|e| e.into_inner());
                        // Loop recomputes from the (possibly re-armed) list.
                        drop(g2);
                        Step::Wait
                    }
                }
            };
            match step {
                Step::Shutdown => return,
                Step::Wait => continue,
                Step::Due => waker.clone().wake(),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::now_unix;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::task::Wake;
    use std::time::Duration;

    struct Counting(Arc<AtomicUsize>);
    impl Wake for Counting {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn setup() -> (Arc<SchedShared>, Arc<AtomicUsize>, std::thread::JoinHandle<()>) {
        let count = Arc::new(AtomicUsize::new(0));
        let shared = SchedShared::new();
        let waker: Waker = Waker::from(Arc::new(Counting(count.clone())));
        let handle = shared.spawn(waker);
        (shared, count, handle)
    }

    fn wait_for(count: &AtomicUsize, want: usize, secs: u64) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(secs);
        while std::time::Instant::now() < deadline {
            if count.load(Ordering::SeqCst) >= want {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        count.load(Ordering::SeqCst) >= want
    }

    #[test]
    fn wakes_at_deadline() {
        let (shared, count, handle) = setup();
        shared.arm(vec![now_unix()]);
        assert!(wait_for(&count, 1, 2), "waker should fire at deadline");
        shared.shutdown();
        let _ = handle.join();
    }

    #[test]
    fn empty_deadlines_do_not_wake() {
        let (shared, count, handle) = setup();
        shared.arm(vec![]);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        shared.shutdown();
        let _ = handle.join();
    }

    #[test]
    fn rearm_replaces_earlier_deadline() {
        let (shared, count, handle) = setup();
        shared.arm(vec![now_unix() + 3600]);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        shared.arm(vec![now_unix()]);
        assert!(wait_for(&count, 1, 2), "re-armed deadline should wake");
        shared.shutdown();
        let _ = handle.join();
    }
}
