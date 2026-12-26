//! The bounded event bridge from the hook engine thread to the UI thread.
//!
//! The keyboard hook runs in its own thread and must never wait for a Slint
//! frame, a font cache or a window procedure. It sends small messages through
//! this queue instead. The UI thread drains the queue from its own event loop
//! and is the only thread that creates windows or touches renderer state.
//!
//! Candidate updates are *snapshots*, not commands that must all be painted:
//! when the UI falls behind rapid keystrokes the queue evicts the oldest
//! candidate snapshot and keeps the newest one. Control events (Hide, Open
//! Settings, Trim, Exit) are retained at the expense of candidate snapshots.
//! The queue is a preallocated `VecDeque` under a very short mutex; the hook
//! never waits on rendering, a window procedure or the working-set trimmer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use avro_hook::windows::CandidateCard;

/// Capacity of the hook-to-UI queue. Candidate updates are snapshots, so a
/// small bound is enough; the queue never grows past this number.
pub const UI_EVENT_CAPACITY: usize = 32;

/// An event produced by the engine and consumed on the UI thread.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// Show or update the hook candidate card.
    ShowCandidates(CandidateCard),
    /// Move the card's highlight to a whole-list row.
    SetCandidateSelection(usize),
    /// Hide the hook candidate card and release its renderer immediately.
    HideCandidates,
    /// A word was committed: trim the process working set asynchronously now.
    TrimWorkingSet,
    /// Switch the shared keyboard mode.
    ModeToggle(bool),
    /// Open Settings at a page (`0..=6`).
    OpenSettings(i32),
    /// Open the in-process Layout Viewer; `None` uses the active layout.
    OpenLayoutViewer(Option<String>),
    /// Bring the Top Bar back from the tray.
    ShowTopBar,
    /// Leave the event loop and shut the process down.
    Exit,
}

fn is_candidate_snapshot(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::ShowCandidates(_) | UiEvent::SetCandidateSelection(_)
    )
}

struct EventQueue {
    events: VecDeque<UiEvent>,
    capacity: usize,
}

impl EventQueue {
    fn lock(queue: &Mutex<Self>) -> std::sync::MutexGuard<'_, Self> {
        queue.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

/// The sending half held by the hook engine and other producers.
#[derive(Clone)]
pub struct UiSender {
    queue: Arc<Mutex<EventQueue>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Coalesces wake-ups: one pending UI pump is enough for any number of
    /// events; the pump clears it before draining and re-arms on a new event.
    wake_pending: Arc<AtomicBool>,
    /// Monotonic keystroke heartbeat. Incrementing this is allocation-free and
    /// lets the UI reset its 400 ms pause-trimmer without queueing an event for
    /// every key.
    activity: Arc<AtomicU64>,
}

impl UiSender {
    /// Queues an event without ever blocking the producer.
    ///
    /// If the queue is full, the oldest candidate snapshot is evicted first.
    /// If there is no stale candidate snapshot to evict, an incoming candidate
    /// snapshot is dropped (it is already stale); a control event drops the
    /// oldest entry instead. `HideCandidates`, `TrimWorkingSet`, `Exit` and the
    /// other control events therefore survive a burst of candidate updates.
    pub fn send(&self, event: UiEvent) {
        {
            let mut queue = EventQueue::lock(&self.queue);
            if queue.events.len() >= queue.capacity {
                if let Some(index) = queue.events.iter().position(is_candidate_snapshot) {
                    queue.events.remove(index);
                } else if is_candidate_snapshot(&event) {
                    // No stale candidate to replace and no room: drop the
                    // incoming snapshot rather than grow or block.
                    return;
                } else {
                    queue.events.pop_front();
                }
            }
            queue.events.push_back(event);
        }
        self.wake();
    }

    /// Publishes a candidate snapshot (latest wins).
    pub fn show_candidates(&self, card: CandidateCard) {
        self.send(UiEvent::ShowCandidates(card));
    }

    /// Hides the card. A hide is a control event, so it is never evicted by
    /// queued candidate snapshots.
    pub fn hide_candidates(&self) {
        self.send(UiEvent::HideCandidates);
    }

    /// Records a real typing key for the 400 ms pause trimmer.
    pub fn note_typing(&self) {
        self.activity.fetch_add(1, Ordering::Relaxed);
        self.wake();
    }

    /// Wakes the UI event loop so it drains the queue / samples the heartbeat.
    pub fn wake(&self) {
        if !self.wake_pending.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }
}

/// The receiving half owned by the UI thread.
pub struct UiReceiver {
    queue: Arc<Mutex<EventQueue>>,
    wake_pending: Arc<AtomicBool>,
    activity: Arc<AtomicU64>,
}

impl UiReceiver {
    /// Marks the pending wake-up as consumed. Called at the start of a pump,
    /// before draining, so an event arriving during the drain schedules a fresh
    /// pump instead of being lost.
    pub fn begin_drain(&self) {
        self.wake_pending.store(false, Ordering::Release);
    }

    /// Drains every queued event in order.
    pub fn drain(&self, mut apply: impl FnMut(UiEvent)) {
        loop {
            let event = {
                let mut queue = EventQueue::lock(&self.queue);
                queue.events.pop_front()
            };
            let Some(event) = event else {
                break;
            };
            apply(event);
        }
    }

    /// The latest keystroke heartbeat consumed by the UI's debounce timer.
    #[must_use]
    pub fn activity_generation(&self) -> u64 {
        self.activity.load(Ordering::Relaxed)
    }
}

/// Creates a bounded bridge. `wake` is called from producer threads and should
/// queue a drain on the UI event loop without blocking.
#[must_use]
pub fn channel(capacity: usize, wake: impl Fn() + Send + Sync + 'static) -> (UiSender, UiReceiver) {
    let capacity = capacity.max(1);
    let queue = Arc::new(Mutex::new(EventQueue {
        events: VecDeque::with_capacity(capacity),
        capacity,
    }));
    let activity = Arc::new(AtomicU64::new(0));
    let wake_pending = Arc::new(AtomicBool::new(false));
    (
        UiSender {
            queue: Arc::clone(&queue),
            wake: Arc::new(wake),
            wake_pending: Arc::clone(&wake_pending),
            activity: Arc::clone(&activity),
        },
        UiReceiver {
            queue,
            wake_pending,
            activity,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use avro_hook::candidates::CardTheme;
    use avro_hook::windows::ScreenRect;

    fn card(word: &str) -> CandidateCard {
        CandidateCard::from_items(
            [String::from(word), String::from("দ্বিতীয়")],
            0,
            ScreenRect {
                left: 1,
                top: 2,
                right: 3,
                bottom: 4,
            },
            CardTheme::Auto,
        )
    }

    #[test]
    fn control_events_are_drained_in_order() {
        let (sender, receiver) = channel(4, || {});
        sender.send(UiEvent::ModeToggle(true));
        sender.send(UiEvent::OpenSettings(3));
        let mut events = Vec::new();
        receiver.drain(|event| events.push(event));
        assert!(matches!(events[0], UiEvent::ModeToggle(true)));
        assert!(matches!(events[1], UiEvent::OpenSettings(3)));
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn a_full_queue_drops_the_oldest_candidate_snapshot() {
        let (sender, receiver) = channel(2, || {});
        sender.show_candidates(card("first"));
        sender.send(UiEvent::ModeToggle(true));
        // Full: the oldest candidate ("first") must be evicted, not "second"
        // and not the mode event.
        sender.show_candidates(card("second"));

        let mut events = Vec::new();
        receiver.drain(|event| events.push(event));
        assert!(matches!(events[0], UiEvent::ModeToggle(true)));
        let UiEvent::ShowCandidates(latest) = &events[1] else {
            panic!("latest candidate snapshot missing");
        };
        assert_eq!(latest.items.first().map(String::as_str), Some("second"));
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn a_hide_survives_a_full_candidate_queue() {
        let (sender, receiver) = channel(2, || {});
        sender.show_candidates(card("old"));
        sender.show_candidates(card("new"));
        sender.hide_candidates();

        let mut events = Vec::new();
        receiver.drain(|event| events.push(event));
        let UiEvent::ShowCandidates(latest) = &events[0] else {
            panic!("newest candidate snapshot missing");
        };
        assert_eq!(latest.items.first().map(String::as_str), Some("new"));
        assert!(matches!(events[1], UiEvent::HideCandidates));
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn typing_heartbeats_do_not_occupy_queue_slots() {
        let (sender, receiver) = channel(1, || {});
        for _ in 0..100 {
            sender.note_typing();
        }
        assert_eq!(receiver.activity_generation(), 100);
        let mut events = Vec::new();
        receiver.drain(|event| events.push(event));
        assert!(events.is_empty());
    }

    #[test]
    fn a_dropped_connection_is_harmless() {
        let (sender, receiver) = channel(1, || {});
        drop(receiver);
        sender.send(UiEvent::ShowTopBar);
        sender.hide_candidates();
    }

    #[test]
    fn wake_ups_are_coalesced_until_the_ui_pump_starts() {
        let wakes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = std::sync::Arc::clone(&wakes);
        let (sender, receiver) = channel(8, move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        for _ in 0..20 {
            sender.note_typing();
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 1, "one pending pump");
        receiver.begin_drain();
        sender.note_typing();
        assert_eq!(wakes.load(Ordering::Relaxed), 2, "re-armed after pump");
        receiver.begin_drain();
        sender.send(UiEvent::HideCandidates);
        assert_eq!(wakes.load(Ordering::Relaxed), 3);
    }
}
