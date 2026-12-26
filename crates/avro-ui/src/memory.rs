//! Working-set trimming for the idle and actively-typing keyboard host.
//!
//! Trimming is intentionally best-effort: Windows may immediately page a hot
//! path back in, and a failure only means pages stay resident. It is never part
//! of the input path. On Windows every automatic trim runs on a dedicated
//! below-normal-priority `avro-memory-trim` worker, never in the hook callback
//! and never in the Slint paint path.

#[cfg(feature = "topbar")]
use std::sync::OnceLock;
#[cfg(feature = "topbar")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "topbar")]
use std::time::Duration;
#[cfg(feature = "topbar")]
use std::time::Instant;

/// How long after the last typing heartbeat the host counts as "typing" for
/// the purpose of periodic idle trims.
#[cfg(feature = "topbar")]
const TYPING_ACTIVE_WINDOW_MS: u64 = 1200;

#[cfg(feature = "topbar")]
static TYPING_CLOCK: OnceLock<Instant> = OnceLock::new();
#[cfg(feature = "topbar")]
static LAST_TYPING_MS: AtomicU64 = AtomicU64::new(0);

/// How long typing must be quiet before the pause trimmer runs.
pub const TYPING_PAUSE_MS: u64 = 400;

/// Asks Windows to page out as much of this process's working set as it can.
///
/// This is the synchronous primitive. The host's runtime paths use
/// [`trim_process_memory_async`] so `EmptyWorkingSet` never competes with a
/// keystroke or a paint. `EmptyWorkingSet` is the documented equivalent of
/// `SetProcessWorkingSetSize(-1, -1)`; pages stay in standby memory and fault
/// back in quickly on the next interaction.
pub fn trim_process_memory() {
    imp::trim();
}

/// Queues a working-set trim on the background `avro-memory-trim` thread.
///
/// Requests are coalesced: a burst of commits and hide events costs at most
/// one pending trim. The hook thread never calls this; the UI thread does, and
/// the trim itself runs off the UI thread too.
pub fn trim_process_memory_async() {
    imp::trim_async();
}

#[cfg(feature = "topbar")]
thread_local! {
    /// One reusable single-shot timer. Re-arming it on every key replaces the
    /// previous deadline, instead of creating a new Slint timer per keystroke
    /// (which left dozens of stale timers alive during a fast burst).
    static TYPING_PAUSE_TIMER: std::cell::RefCell<Option<slint::Timer>> =
        const { std::cell::RefCell::new(None) };
}

/// Notes a real typing key on the UI thread and arms the 400 ms pause trimmer.
///
/// Called from the UI event pump after it observes the hook thread's
/// allocation-free heartbeat. Calling this on every key restarts the same
/// single-shot timer, so only the last deadline in a burst fires the trim.
#[cfg(feature = "topbar")]
pub fn note_typing_activity() {
    let clock = TYPING_CLOCK.get_or_init(Instant::now);
    let elapsed = u64::try_from(clock.elapsed().as_millis()).unwrap_or(u64::MAX);
    LAST_TYPING_MS.store(elapsed, Ordering::Relaxed);
    TYPING_PAUSE_TIMER.with(|slot| {
        let mut slot = slot.borrow_mut();
        let timer = slot.get_or_insert_with(slint::Timer::default);
        timer.stop();
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(TYPING_PAUSE_MS),
            trim_process_memory_async,
        );
    });
}

/// Whether a real typing heartbeat arrived within the last
/// [`TYPING_ACTIVE_WINDOW_MS`] milliseconds.
///
/// The periodic idle trimmer uses this to avoid paging out the candidate card
/// and font cache while the user is in the middle of a word. It is a plain
/// atomic read and never allocates or blocks.
#[cfg(feature = "topbar")]
#[must_use]
pub fn typing_recently() -> bool {
    let Some(clock) = TYPING_CLOCK.get() else {
        return false;
    };
    let now = u64::try_from(clock.elapsed().as_millis()).unwrap_or(u64::MAX);
    let last = LAST_TYPING_MS.load(Ordering::Relaxed);
    now.saturating_sub(last) < TYPING_ACTIVE_WINDOW_MS
}

#[cfg(all(windows, feature = "settings-file"))]
mod imp {
    use std::sync::OnceLock;
    use std::sync::mpsc::{SyncSender, sync_channel};
    use std::thread;

    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    /// `THREAD_PRIORITY_BELOW_NORMAL`: paging work must not preempt typing or
    /// the first frame of the next candidate card.
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -2;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }

    static WORKER: OnceLock<Option<SyncSender<()>>> = OnceLock::new();

    pub(super) fn trim() {
        // SAFETY: `GetCurrentProcess` returns the process pseudo-handle, which
        // is always valid for `EmptyWorkingSet` and must not be closed.
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }

    fn worker() -> &'static Option<SyncSender<()>> {
        WORKER.get_or_init(|| {
            // One slot: further requests while a trim is pending are coalesced.
            let (tx, rx) = sync_channel::<()>(1);
            let spawned = thread::Builder::new()
                .name(String::from("avro-memory-trim"))
                // The worker only calls EmptyWorkingSet; a small stack avoids
                // reserving/committing a default 1-2 MB for it.
                .stack_size(64 * 1024)
                .spawn(move || {
                    // SAFETY: `GetCurrentThread` is a valid pseudo-handle for
                    // the calling thread and the priority value is documented.
                    unsafe {
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    while rx.recv().is_ok() {
                        trim();
                    }
                });
            // If the OS refuses the thread, callers fall back to a direct trim
            // instead of silently never trimming.
            spawned.ok().map(|_| tx)
        })
    }

    pub(super) fn trim_async() {
        let Some(sender) = worker() else {
            trim();
            return;
        };
        // Never block the UI thread waiting for the previous trim to finish.
        let _ = sender.try_send(());
    }
}

#[cfg(not(all(windows, feature = "settings-file")))]
mod imp {
    pub(super) fn trim() {}

    pub(super) fn trim_async() {
        trim();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn trimming_is_safe_to_call_at_any_time() {
        super::trim_process_memory();
        super::trim_process_memory_async();
        assert_eq!(super::TYPING_PAUSE_MS, 400);
    }

    #[cfg(feature = "topbar")]
    #[test]
    fn the_pause_timer_can_be_rearmed_safely() {
        super::note_typing_activity();
        assert!(super::typing_recently());
        super::note_typing_activity();
    }
}
