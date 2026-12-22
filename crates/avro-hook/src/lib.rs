//! Low-level Windows keyboard hook fallback backend.
//!
//! The pure modules are platform-neutral and tested everywhere:
//! * [`key`] turns a `KBDLLHOOKSTRUCT` observation into an engine event and
//!   recognises the hook's own injected events;
//! * [`plan`] turns an engine `Edit` into the ordered `SendInput` command list
//!   (Backspace down/up pairs followed by UTF-16 Unicode down/up pairs);
//! * [`arbitration`] decides whether the hook, the TSF text service or nobody
//!   owns a key, and keeps configured global hotkeys out of the engine;
//! * [`candidates`] holds the candidate-list arithmetic the hook's phonetic
//!   popup shares with the shell and the word-tracking helpers its edits need.
//!
//! On Windows the `windows` module installs the `WH_KEYBOARD_LL` hook, injects
//! commands with `SendInput` using a unique `dwExtraInfo` tag, ignores synthetic
//! events, reports the caret rectangle through `GetGUIThreadInfo` with mouse and
//! foreground-window fallbacks, and reloads its store when [`avro_ipc`] reports
//! a newer configuration version.

pub mod arbitration;
pub mod candidates;
pub mod key;
pub mod plan;
pub mod store;

#[cfg(windows)]
pub mod windows;
