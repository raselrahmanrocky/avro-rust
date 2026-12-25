//! Cross-process settings-change notification for the Windows backends.
//!
//! The settings UI writes the config file atomically and then publishes a new
//! monotonic version in a named shared-memory page (`Local\AvroConfigSync`)
//! and signals a named event (`Local\AvroConfigSyncEvent`). TSF sessions and
//! the low-level hook read [`current_version`] cheaply and reload their store
//! when the value passes the config version they last applied.
//!
//! On non-Windows targets the same API is backed by an in-process atomic so
//! the workspace builds and tests everywhere.
//!
//! The crate also carries the length-prefixed JSON protocol and Named Pipe
//! transport used to synchronise the Top Bar with the TSF profiles.

pub mod pipe;
pub mod protocol;

pub use pipe::{PIPE_NAME, PipeClient, PipeReader, PipeServer, PipeWriter};
pub use protocol::{
    IpcMessage, KeyboardLayout, OutputMode, WindowsProfileKind, apply_activated_profile,
    encode_frame, read_message, resolve_target_profile, write_message,
};

/// Name of the shared-memory page carrying the config version.
pub const MAPPING_NAME: &str = "Local\\AvroConfigSync";
/// Name of the event signalled after a version publish.
pub const EVENT_NAME: &str = "Local\\AvroConfigSyncEvent";

/// Returns `Some(version)` when `current` is newer than `seen`.
#[must_use]
pub fn newer_version(current: u64, seen: u64) -> Option<u64> {
    (current > seen).then_some(current)
}

/// The next version after `current`; never returns `0`, which means "absent".
#[must_use]
pub fn next_version(current: u64) -> u64 {
    current.saturating_add(1).max(1)
}

/// Current shared config version; `0` when nothing has published yet.
#[must_use]
pub fn current_version() -> u64 {
    platform::current_version()
}

/// Publishes `version` to the shared page and signals the change event.
///
/// The caller writes the config file with the same `config_version` first, so
/// a reader that sees the new version also finds the new file.
pub fn publish(version: u64) {
    platform::publish(version);
}

/// Increments the shared version, signals the change event and returns the
/// new value.
pub fn bump() -> u64 {
    platform::bump()
}

/// Returns `Some(version)` when the shared version is newer than `seen`.
#[must_use]
pub fn changed_since(seen: u64) -> Option<u64> {
    newer_version(current_version(), seen)
}

/// Byte offset of the shared keyboard-mode flag in the mapping page.
const MODE_OFFSET: usize = 8;
/// Mode byte value meaning English (pass keys to the host).
const MODE_ENGLISH: u8 = 1;
/// Mode byte value meaning Bangla.
const MODE_BANGLA: u8 = 2;

/// Decodes the mode byte; zero (nothing published) answers `None`.
#[must_use]
fn decode_mode(byte: u8) -> Option<bool> {
    match byte {
        MODE_ENGLISH => Some(false),
        MODE_BANGLA => Some(true),
        _ => None,
    }
}

/// Encodes the mode byte published to backends.
#[must_use]
fn encode_mode(is_bangla: bool) -> u8 {
    if is_bangla { MODE_BANGLA } else { MODE_ENGLISH }
}

/// The keyboard mode the Top Bar last published.
///
/// `None` means nothing has published since the shared page was created, which
/// readers treat as Bangla so an IME still starts in typing mode.
#[must_use]
pub fn keyboard_mode() -> Option<bool> {
    platform::keyboard_mode()
}

/// The keyboard mode for a backend, defaulting to Bangla when unset.
#[must_use]
pub fn keyboard_mode_or_bangla() -> bool {
    keyboard_mode().unwrap_or(true)
}

/// Publishes the keyboard mode without bumping the config version.
///
/// TSF sessions and the low-level hook read this before handling a key so the
/// Top Bar's language button and mode hotkey change what actually gets typed.
pub fn publish_keyboard_mode(is_bangla: bool) {
    platform::publish_keyboard_mode(is_bangla);
}

#[cfg(windows)]
mod platform {
    use std::cell::RefCell;
    use std::ptr;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, OpenFileMappingW, PAGE_READWRITE,
        UnmapViewOfFile,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
    };
    use windows::core::PCWSTR;

    use super::{EVENT_NAME, MAPPING_NAME, MODE_OFFSET, decode_mode, encode_mode, next_version};

    const PAGE_SIZE: usize = 64;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct View {
        mapping: HANDLE,
        base: *mut u8,
    }

    impl View {
        fn open() -> Option<Self> {
            let name = wide(MAPPING_NAME);
            // Try the existing page first so the creator's contents are never
            // replaced; fall back to creating the page with zeroed memory.
            let mapping =
                unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(name.as_ptr())) }
                    .or_else(|_| unsafe {
                        CreateFileMappingW(
                            INVALID_HANDLE_VALUE,
                            None,
                            PAGE_READWRITE,
                            0,
                            PAGE_SIZE as u32,
                            PCWSTR(name.as_ptr()),
                        )
                    })
                    .ok()?;
            let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, PAGE_SIZE) };
            if view.Value.is_null() {
                unsafe {
                    let _ = CloseHandle(mapping);
                }
                return None;
            }
            Some(Self {
                mapping,
                base: view.Value.cast::<u8>(),
            })
        }

        fn read_version(&self) -> u64 {
            let mut bytes = [0_u8; 8];
            unsafe {
                ptr::copy_nonoverlapping(self.base, bytes.as_mut_ptr(), bytes.len());
            }
            u64::from_le_bytes(bytes)
        }

        fn write_version(&self, version: u64) {
            let bytes = version.to_le_bytes();
            unsafe {
                ptr::copy_nonoverlapping(bytes.as_ptr(), self.base, bytes.len());
            }
        }

        fn read_mode(&self) -> Option<bool> {
            // SAFETY: the mapping is at least PAGE_SIZE bytes and MODE_OFFSET
            // is inside that page.
            let byte = unsafe { *self.base.add(MODE_OFFSET) };
            decode_mode(byte)
        }

        fn write_mode(&self, is_bangla: bool) {
            // SAFETY: MODE_OFFSET is inside the mapped page.
            unsafe {
                *self.base.add(MODE_OFFSET) = encode_mode(is_bangla);
            }
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            unsafe {
                let _ =
                    UnmapViewOfFile(windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                        Value: self.base.cast(),
                    });
                let _ = CloseHandle(self.mapping);
            }
        }
    }

    thread_local! {
        static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    }

    fn with_view<T>(f: impl FnOnce(&View) -> T) -> Option<T> {
        VIEW.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = View::open();
            }
            slot.as_ref().map(f)
        })
    }

    fn signal_event() {
        let name = wide(EVENT_NAME);
        let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) }
            .or_else(|_| unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) });
        if let Ok(handle) = event {
            unsafe {
                let _ = SetEvent(handle);
                let _ = CloseHandle(handle);
            }
        }
    }

    pub(super) fn current_version() -> u64 {
        with_view(View::read_version).unwrap_or(0)
    }

    pub(super) fn publish(version: u64) {
        with_view(|view| view.write_version(version));
        signal_event();
    }

    pub(super) fn bump() -> u64 {
        let version = with_view(|view| {
            let next = next_version(view.read_version());
            view.write_version(next);
            next
        })
        .unwrap_or(1);
        signal_event();
        version
    }

    pub(super) fn keyboard_mode() -> Option<bool> {
        with_view(View::read_mode).flatten()
    }

    pub(super) fn publish_keyboard_mode(is_bangla: bool) {
        with_view(|view| view.write_mode(is_bangla));
    }
}

#[cfg(not(windows))]
mod platform {
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

    use super::{decode_mode, encode_mode, next_version};

    static VERSION: AtomicU64 = AtomicU64::new(0);
    static MODE: AtomicU8 = AtomicU8::new(0);

    pub(super) fn current_version() -> u64 {
        VERSION.load(Ordering::SeqCst)
    }

    pub(super) fn publish(version: u64) {
        VERSION.store(version, Ordering::SeqCst);
    }

    pub(super) fn bump() -> u64 {
        let mut current = VERSION.load(Ordering::SeqCst);
        loop {
            let next = next_version(current);
            match VERSION.compare_exchange(current, next, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return next,
                Err(actual) => current = actual,
            }
        }
    }

    pub(super) fn keyboard_mode() -> Option<bool> {
        decode_mode(MODE.load(Ordering::SeqCst))
    }

    pub(super) fn publish_keyboard_mode(is_bangla: bool) {
        MODE.store(encode_mode(is_bangla), Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_version_counts_as_a_change() {
        assert_eq!(newer_version(5, 5), None);
        assert_eq!(newer_version(4, 5), None);
        assert_eq!(newer_version(6, 5), Some(6));
        assert_eq!(newer_version(1, 0), Some(1));
    }

    #[test]
    fn the_first_bump_starts_at_one() {
        assert_eq!(next_version(0), 1);
        assert_eq!(next_version(41), 42);
        assert_eq!(next_version(u64::MAX), u64::MAX);
    }

    #[test]
    fn the_mode_byte_round_trips_and_zero_is_unset() {
        assert_eq!(decode_mode(0), None);
        assert_eq!(decode_mode(encode_mode(true)), Some(true));
        assert_eq!(decode_mode(encode_mode(false)), Some(false));
        assert_eq!(decode_mode(encode_mode(true)), Some(true));
    }
}
