//! The bounded event bridge from the hook engine thread to the UI thread.
//!
//! The keyboard hook runs in its own thread and must never wait for a Slint
//! frame, a font cache or a window procedure. It sends small messages through
//! this channel instead. The UI thread drains the receiver from its own event
//! loop and is the only thread that creates windows or touches renderer state.
//!
//! `Send`/`Sync` is implemented by the channel and by an opaque wake callback;
//! no Slint component is ever sent across the boundary.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

use avro_hook::windows::CandidateCard;

/// Capacity of the hook-to-UI queue. Candidate updates are snapshots, so a
/// small bound is enough; the hook never blocks when it fills.
pub const UI_EVENT_CAPACITY: usize = 256;

/// An event produced by the engine and consumed on the UI thread.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// Show or update the hook candidate card.
    ShowCandidates(CandidateCard),
    /// Move the card's highlight to a whole-list row.
    SetCandidateSelection(usize),
    /// Hide the hook candidate card.
    HideCandidates,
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

/// The sending half held by the hook engine and other producers.
#[derive(Clone)]
pub struct UiSender {
    tx: SyncSender<UiEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    hide_pending: Arc<AtomicBool>,
}

impl UiSender {
    /// Sends an ordinary event without ever blocking the producer.
    ///
    /// A full queue means the UI has not caught up with 256 updates. Dropping a
    /// stale candidate snapshot is preferable to adding latency to a keystroke;
    /// the next key will send a fresh snapshot. `HideCandidates` has a separate
    /// overflow flag in [`UiSender::hide_candidates`] so a dismissal cannot be
    /// lost that way.
    pub fn send(&self, event: UiEvent) {
        if self.tx.try_send(event).is_ok() {
            self.wake();
        }
    }

    /// Hides the card, even when the bounded queue is momentarily full.
    pub fn hide_candidates(&self) {
        match self.tx.try_send(UiEvent::HideCandidates) {
            Ok(()) | Err(TrySendError::Disconnected(_)) => {}
            Err(TrySendError::Full(_)) => {
                self.hide_pending.store(true, Ordering::Release);
            }
        }
        self.wake();
    }

    /// Wakes the UI event loop so it drains the queue.
    pub fn wake(&self) {
        (self.wake)();
    }
}

/// The receiving half owned by the UI thread.
pub struct UiReceiver {
    rx: Receiver<UiEvent>,
    hide_pending: Arc<AtomicBool>,
}

impl UiReceiver {
    /// Drains every queued event in order, applying an overflow hide last.
    pub fn drain(&self, mut apply: impl FnMut(UiEvent)) {
        loop {
            while let Ok(event) = self.rx.try_recv() {
                apply(event);
            }
            if self.hide_pending.swap(false, Ordering::AcqRel) {
                apply(UiEvent::HideCandidates);
            } else {
                break;
            }
        }
    }
}

/// Creates a bounded bridge. `wake` is called from producer threads and should
/// queue a drain on the UI event loop without blocking.
#[must_use]
pub fn channel(capacity: usize, wake: impl Fn() + Send + Sync + 'static) -> (UiSender, UiReceiver) {
    let (tx, rx) = sync_channel(capacity.max(1));
    let hide_pending = Arc::new(AtomicBool::new(false));
    (
        UiSender {
            tx,
            wake: Arc::new(wake),
            hide_pending: Arc::clone(&hide_pending),
        },
        UiReceiver { rx, hide_pending },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draining_preserves_order_and_an_overflow_hide_is_applied_last() {
        let (sender, receiver) = channel(2, || {});
        sender.send(UiEvent::ModeToggle(true));
        sender.send(UiEvent::OpenSettings(3));
        // The two-slot queue is full; the hide must still survive via its flag.
        sender.hide_candidates();

        let mut events = Vec::new();
        receiver.drain(|event| events.push(event));
        assert!(matches!(events[0], UiEvent::ModeToggle(true)));
        assert!(matches!(events[1], UiEvent::OpenSettings(3)));
        assert!(matches!(events[2], UiEvent::HideCandidates));
        assert_eq!(events.len(), 3);
    }

    #[test]
    fn a_dropped_connection_is_harmless() {
        let (sender, receiver) = channel(1, || {});
        drop(receiver);
        sender.send(UiEvent::ShowTopBar);
        sender.hide_candidates();
    }
}
