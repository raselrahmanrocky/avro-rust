//! Per-window keyboard state for the "Per Application Window" mode-switch
//! option (`Global output` page in Settings).
//!
//! This module is platform-neutral: windows are identified by their native
//! handle value (`isize`), and liveness checks are injected through
//! [`WindowStateManager::prune`] so the shell can pass `IsWindow` on Windows
//! and tests can simulate destroyed windows.

use std::collections::HashMap;

use crate::OutputMode;
use crate::dispatch::KeyboardMode;

/// Everything the Top Bar remembers for one application window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowKeyboardState {
    /// English (`SysDefault`) or Bangla input.
    pub mode: KeyboardMode,
    /// Unicode or ANSI output selection.
    pub output_mode: OutputMode,
    /// The active layout's menu label, e.g. `Avro Phonetic`.
    pub layout_name: String,
    /// The active ANSI encoding label, e.g. `V2 (Bijoy Modern)`.
    pub ansi_encoding: String,
}

/// The table of remembered window states and the fallback state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowStateManager {
    states: HashMap<isize, WindowKeyboardState>,
    default_state: WindowKeyboardState,
}

impl Default for WindowStateManager {
    fn default() -> Self {
        Self::new(WindowKeyboardState::default())
    }
}

impl WindowStateManager {
    /// Creates an empty table with `default_state` as its fallback.
    #[must_use]
    pub fn new(default_state: WindowKeyboardState) -> Self {
        Self {
            states: HashMap::new(),
            default_state,
        }
    }

    /// The fallback state used when no state has been remembered yet.
    #[must_use]
    pub fn default_state(&self) -> &WindowKeyboardState {
        &self.default_state
    }

    /// Replaces the fallback state.
    pub fn set_default_state(&mut self, state: WindowKeyboardState) {
        self.default_state = state;
    }

    /// The state remembered for `hwnd`, if any.
    #[must_use]
    pub fn state(&self, hwnd: isize) -> Option<&WindowKeyboardState> {
        self.states.get(&hwnd)
    }

    /// Remembers `state` for `hwnd`. A zero handle (own window, shell) is
    /// ignored.
    pub fn remember(&mut self, hwnd: isize, state: WindowKeyboardState) {
        if hwnd != 0 {
            self.states.insert(hwnd, state);
        }
    }

    /// Drops the remembered state for `hwnd`.
    pub fn forget(&mut self, hwnd: isize) -> Option<WindowKeyboardState> {
        self.states.remove(&hwnd)
    }

    /// Forgets every remembered window.
    pub fn clear(&mut self) {
        self.states.clear();
    }

    /// The number of remembered windows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether no window state is remembered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Removes entries whose handle is no longer alive.
    ///
    /// Pass [`IsWindow`](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-iswindow)
    /// on Windows. Returns the number of entries removed.
    pub fn prune(&mut self, is_alive: impl Fn(isize) -> bool) -> usize {
        let before = self.states.len();
        self.states.retain(|&hwnd, _| is_alive(hwnd));
        before.saturating_sub(self.states.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bangla_ansi() -> WindowKeyboardState {
        WindowKeyboardState {
            mode: KeyboardMode::Bangla,
            output_mode: OutputMode::Ansi,
            layout_name: String::from("Avro Phonetic (English to Bangla)"),
            ansi_encoding: String::from("V2 (Bijoy Modern)"),
        }
    }

    #[test]
    fn remembers_each_window_independently() {
        let mut manager = WindowStateManager::default();
        let one = bangla_ansi();
        let two = WindowKeyboardState {
            output_mode: OutputMode::Unicode,
            ..one.clone()
        };
        manager.remember(1, one.clone());
        manager.remember(2, two.clone());
        manager.remember(0, WindowKeyboardState::default());

        assert_eq!(manager.len(), 2);
        assert_eq!(manager.state(1), Some(&one));
        assert_eq!(manager.state(2), Some(&two));
        assert_eq!(manager.state(0), None);
    }

    #[test]
    fn pruning_drops_only_destroyed_windows() {
        let mut manager = WindowStateManager::default();
        manager.remember(1, bangla_ansi());
        manager.remember(2, bangla_ansi());
        manager.remember(3, bangla_ansi());

        let removed = manager.prune(|hwnd| hwnd != 2);
        assert_eq!(removed, 1);
        assert!(manager.state(1).is_some());
        assert!(manager.state(2).is_none());
        assert!(manager.state(3).is_some());
    }

    #[test]
    fn clear_and_forget_remove_entries() {
        let mut manager = WindowStateManager::default();
        manager.remember(1, bangla_ansi());
        manager.remember(2, bangla_ansi());
        assert!(manager.forget(1).is_some());
        assert_eq!(manager.len(), 1);
        manager.clear();
        assert!(manager.is_empty());
    }
}
