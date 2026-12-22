//! Keeps the Top Bar's Bangla/English mode and the Windows input language in
//! step.
//!
//! The Windows taskbar indicator and the language each application types in are
//! owned by the Text Services Framework, not by Avro. Two directions exist:
//!
//! * **Avro to Windows:** [`switch_windows_input_language`] selects the Avro
//!   Bengali text-service profile through `ITfInputProcessorProfileMgr` for
//!   Bangla, and the installed English keyboard layout for English. When the
//!   profile manager cannot move the foreground thread (notably the English
//!   keyboard layout on Windows 10), it posts `WM_INPUTLANGCHANGEREQUEST` to
//!   the target window as the direct fallback.
//! * **Windows to Avro:** [`active_windows_bangla`] reads the foreground
//!   application's keyboard layout. [`LocaleFollower`] debounces that reading
//!   and ignores the window in which Avro's own switch is still settling, so a
//!   change made with Win+Space or the taskbar flyout reaches the Top Bar
//!   without the two sides echoing each other.
//!
//! Off Windows the switch is refused and no language is observed; the debounce
//! state machine stays pure and is tested on every platform.

use std::time::{Duration, Instant};

/// How long a programmatic switch ignores the language Windows reports while
/// the request reaches the foreground window.
const SWITCH_SETTLE: Duration = Duration::from_millis(600);

/// How long an externally observed language must stay unchanged before the Top
/// Bar adopts it.
const OBSERVE_STABLE: Duration = Duration::from_millis(150);

/// The keyboard layout id (KLID) for the Settings dialog's Bangla locale
/// index: `0` India, `1` Bangladesh, `2` Assamese.
#[must_use]
pub fn bangla_klid(bangla_locale: i32) -> &'static str {
    match bangla_locale {
        0 => "00000449",
        2 => "0000044D",
        _ => "00000845",
    }
}

/// Whether an input-language id names one of the Bangla locales.
fn is_bangla_langid(langid: u16) -> bool {
    matches!(langid, 0x0845 | 0x0449 | 0x044D)
}

/// Whether a keyboard layout handle carries a Bangla language id.
fn is_bangla_hkl(hkl: isize) -> bool {
    let langid = (hkl as usize & 0xFFFF) as u16;
    is_bangla_langid(langid)
}

/// Debounces Windows' reported input language and suppresses the echo of
/// Avro's own switches.
///
/// A different language has to be observed for [`OBSERVE_STABLE`] before the
/// bar adopts it; a transient reading during an application switch is
/// discarded. After [`LocaleFollower::suppress`] no observation is considered
/// until [`SWITCH_SETTLE`] has passed, which leaves a programmatic switch time
/// to move the foreground thread.
#[derive(Debug, Default)]
pub struct LocaleFollower {
    /// The differing observation seen so far and when it was first seen.
    candidate: Option<(bool, Instant)>,
    /// Until when observations are ignored after a programmatic switch.
    suppressed_until: Option<Instant>,
}

impl LocaleFollower {
    /// Marks a programmatic language switch now, so Windows' report of the
    /// previous language is not mistaken for an external change.
    pub fn suppress(&mut self, now: Instant) {
        self.candidate = None;
        self.suppressed_until = Some(now + SWITCH_SETTLE);
    }

    /// Feeds one observation of the foreground application's language.
    ///
    /// Returns `Some(is_bangla)` only when a stable observation differs from
    /// `current` and no programmatic switch is settling.
    pub fn observe(&mut self, observed: Option<bool>, current: bool, now: Instant) -> Option<bool> {
        if let Some(until) = self.suppressed_until {
            if now < until {
                return None;
            }
            self.suppressed_until = None;
        }
        let Some(observed) = observed else {
            self.candidate = None;
            return None;
        };
        if observed == current {
            self.candidate = None;
            return None;
        }
        match self.candidate {
            Some((candidate, since)) if candidate == observed => {
                if now.saturating_duration_since(since) >= OBSERVE_STABLE {
                    self.candidate = None;
                    Some(observed)
                } else {
                    None
                }
            }
            _ => {
                self.candidate = Some((observed, now));
                None
            }
        }
    }
}

/// Switches the foreground application's Windows input language.
///
/// `to_bangla` selects the Avro Bengali profile (or the Bangla keyboard layout
/// for the chosen locale); `false` selects the installed English layout.
/// Returns whether a TSF activation or a language-change request was sent.
pub fn switch_windows_input_language(to_bangla: bool, bangla_locale: i32) -> bool {
    imp::switch_language(to_bangla, bangla_locale)
}

/// Reads whether the foreground application is typing in a Bangla language
/// right now, or `None` when there is no foreground application to inspect.
#[must_use]
pub fn active_windows_bangla() -> Option<bool> {
    imp::active_windows_bangla()
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        ACTIVATE_KEYBOARD_LAYOUT_FLAGS, GetKeyboardLayout, GetKeyboardLayoutList, HKL,
        LoadKeyboardLayoutW,
    };
    use windows::Win32::UI::TextServices::{
        CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, TF_INPUTPROCESSORPROFILE,
        TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
        WM_INPUTLANGCHANGEREQUEST,
    };
    use windows::core::{GUID, IUnknown, PCWSTR};

    /// The Avro text service's class and profile identifiers.
    const AVRO_CLSID: GUID = GUID::from_u128(0x7c0a_4b9e_2d61_4f8a_9b3e_5a1d_8c7f_2e40);
    const AVRO_PROFILE: GUID = GUID::from_u128(0xa3e1_d6b2_8c4f_4f0a_b7d2_1e9c_6a5f_3b21);
    /// Bengali (Bangladesh), the language id the Avro profile is registered
    /// under.
    const BANGLA_LANGID: u16 = 0x0845;
    const ENGLISH_LANGID: u16 = 0x0409;
    const ENGLISH_KLID: &str = "00000409";

    /// The last non-Bangla layout a switch to Bangla left behind, so the
    /// English switch can restore the user's own layout.
    static PREVIOUS_LAYOUT: AtomicIsize = AtomicIsize::new(0);

    /// Keeps COM initialized for one switch call.
    struct Com {
        owned: bool,
    }

    impl Com {
        fn init() -> Option<Self> {
            // SAFETY: no reserved pointer and a fixed apartment model are both
            // allowed by the contract.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr.0 < 0 {
                // A host may already have initialized this thread. 0x80010106
                // is RPC_E_CHANGED_MODE; the profile API works in either
                // apartment.
                if hr.0 != 0x8001_0106u32 as i32 {
                    return None;
                }
                return Some(Self { owned: false });
            }
            Some(Self { owned: true })
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.owned {
                // SAFETY: balanced with the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn profile_manager() -> Option<ITfInputProcessorProfileMgr> {
        // SAFETY: the class id names the platform profile manager and the
        // requested interface is an in-process COM interface.
        unsafe {
            CoCreateInstance(
                &CLSID_TF_InputProcessorProfiles,
                None::<&IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .ok()
    }

    /// Finds the Avro profile under Bengali, falling back to the known
    /// identifiers when enumeration is unavailable.
    fn avro_profile(manager: &ITfInputProcessorProfileMgr) -> (u16, GUID, GUID) {
        // SAFETY: the manager is live; enumeration asks for the Bengali list.
        if let Ok(profiles) = unsafe { manager.EnumProfiles(BANGLA_LANGID) } {
            loop {
                let mut entries = [TF_INPUTPROCESSORPROFILE::default()];
                let mut fetched = 0_u32;
                // SAFETY: `entries` is writable for its whole length and
                // `fetched` is a live out-pointer.
                let result = unsafe { profiles.Next(&mut entries, &raw mut fetched) };
                if result.is_err() || fetched == 0 {
                    break;
                }
                let profile = entries[0];
                if profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR
                    && profile.clsid == AVRO_CLSID
                    && profile.guidProfile == AVRO_PROFILE
                {
                    return (profile.langid, profile.clsid, profile.guidProfile);
                }
            }
        }
        (BANGLA_LANGID, AVRO_CLSID, AVRO_PROFILE)
    }

    fn klid_langid(klid: &str) -> u16 {
        klid.get(4..8)
            .and_then(|hex| u16::from_str_radix(hex, 16).ok())
            .unwrap_or(BANGLA_LANGID)
    }

    fn installed_hkl_for(langid: u16) -> Option<HKL> {
        // SAFETY: a null list asks for the number of layouts.
        let count = unsafe { GetKeyboardLayoutList(None) };
        if count <= 0 {
            return None;
        }
        let mut layouts = vec![HKL::default(); usize::try_from(count).unwrap_or(0)];
        // SAFETY: the buffer holds `layouts.len()` entries.
        let filled = unsafe { GetKeyboardLayoutList(Some(layouts.as_mut_slice())) };
        let filled = usize::try_from(filled).unwrap_or(0).min(layouts.len());
        layouts[..filled]
            .iter()
            .copied()
            .find(|hkl| (hkl.0 as usize & 0xFFFF) as u16 == langid)
    }

    fn load_layout(klid: &str, langid: u16) -> Option<HKL> {
        let wide: Vec<u16> = klid.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated and lives through the call; zero
        // flags load without activating.
        let loaded = unsafe {
            LoadKeyboardLayoutW(PCWSTR(wide.as_ptr()), ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0))
        }
        .ok()?;
        // The substitute mapping can answer a layout with another language id;
        // pair the loaded device handle with the language that was asked for.
        let value = (loaded.0 as usize & 0xFFFF_0000) | usize::from(langid);
        Some(HKL(value as *mut c_void))
    }

    fn layout_hkl(klid: &str, langid: u16) -> Option<HKL> {
        installed_hkl_for(langid).or_else(|| load_layout(klid, langid))
    }

    /// The keyboard layout of a window's focused thread, preferring the focused
    /// child when it belongs to another thread.
    fn focused_layout(window: HWND) -> Option<HKL> {
        // SAFETY: `window` is a live handle and the null pid pointer is allowed.
        let thread = unsafe { GetWindowThreadProcessId(window, None) };
        if thread == 0 {
            return None;
        }
        let size = u32::try_from(std::mem::size_of::<GUITHREADINFO>()).unwrap_or(0);
        if size == 0 {
            return None;
        }
        let mut info = GUITHREADINFO {
            cbSize: size,
            ..Default::default()
        };
        // SAFETY: `info` is live and sized by `cbSize`, and `thread` is non-zero.
        let focus = if unsafe { GetGUIThreadInfo(thread, &raw mut info) }.is_ok()
            && !info.hwndFocus.0.is_null()
        {
            // SAFETY: `hwndFocus` came from `GetGUIThreadInfo` for this thread.
            let focus_thread = unsafe { GetWindowThreadProcessId(info.hwndFocus, None) };
            if focus_thread != 0 {
                focus_thread
            } else {
                thread
            }
        } else {
            thread
        };
        // SAFETY: `focus` is a thread id in this session.
        Some(unsafe { GetKeyboardLayout(focus) })
    }

    fn post_language(window: HWND, hkl: HKL) -> bool {
        // SAFETY: `window` is a live window handle and the other values are
        // plain message parameters.
        unsafe {
            PostMessageW(
                Some(window),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(hkl.0 as isize),
            )
        }
        .is_ok()
    }

    pub(super) fn active_windows_bangla() -> Option<bool> {
        let foreground = crate::window_mode::foreground_app_window();
        if foreground == 0 {
            return None;
        }
        let layout = focused_layout(HWND(foreground as *mut c_void))?;
        Some(super::is_bangla_hkl(layout.0 as isize))
    }

    pub(super) fn switch_language(to_bangla: bool, bangla_locale: i32) -> bool {
        let foreground = crate::window_mode::foreground_app_window();
        let target = if foreground != 0 {
            foreground
        } else {
            crate::window_mode::last_app_window()
        };
        if target == 0 {
            return false;
        }
        let window = HWND(target as *mut c_void);
        let _com = Com::init();
        let manager = _com.as_ref().and_then(|_| profile_manager());

        if to_bangla {
            let klid = super::bangla_klid(bangla_locale);
            let langid = klid_langid(klid);
            if let Some(current) = focused_layout(window) {
                let current_hkl = current.0 as isize;
                if !super::is_bangla_hkl(current_hkl) {
                    PREVIOUS_LAYOUT.store(current_hkl, Ordering::Release);
                }
            }
            let mut changed = false;
            if foreground == target
                && langid == BANGLA_LANGID
                && let Some(manager) = manager.as_ref()
            {
                let (profile_langid, clsid, guid) = avro_profile(manager);
                // SAFETY: the profile manager is live and the identifiers are
                // valid for this call.
                let activated = unsafe {
                    manager.ActivateProfile(
                        TF_PROFILETYPE_INPUTPROCESSOR,
                        profile_langid,
                        &raw const clsid,
                        &raw const guid,
                        HKL::default(),
                        TF_IPPMF_FORSESSION,
                    )
                }
                .is_ok();
                changed |= activated;
            }
            let already_bangla =
                focused_layout(window).is_some_and(|hkl| super::is_bangla_hkl(hkl.0 as isize));
            if !already_bangla && let Some(hkl) = layout_hkl(klid, langid) {
                changed |= post_language(window, hkl);
            }
            changed
        } else {
            let previous = PREVIOUS_LAYOUT.swap(0, Ordering::AcqRel);
            let preferred = if previous != 0 && !super::is_bangla_hkl(previous) {
                Some(HKL(previous as *mut c_void))
            } else {
                None
            };
            let Some(hkl) = preferred
                .or_else(|| installed_hkl_for(ENGLISH_LANGID))
                .or_else(|| load_layout(ENGLISH_KLID, ENGLISH_LANGID))
            else {
                return false;
            };
            let mut changed = false;
            if let Some(manager) = manager.as_ref() {
                let empty = GUID::zeroed();
                // Best-effort: Windows 10 reports S_OK for a keyboard-layout
                // profile but does not move the foreground thread, so the
                // posted request below is the one that changes the indicator.
                // SAFETY: the manager is live and the empty identifiers are the
                // documented form for a keyboard layout.
                let _ = unsafe {
                    manager.ActivateProfile(
                        TF_PROFILETYPE_KEYBOARDLAYOUT,
                        ENGLISH_LANGID,
                        &raw const empty,
                        &raw const empty,
                        hkl,
                        TF_IPPMF_FORSESSION,
                    )
                };
            }
            let already_other = focused_layout(window)
                .is_some_and(|current| !super::is_bangla_hkl(current.0 as isize));
            if !already_other && post_language(window, hkl) {
                changed = true;
            }
            changed
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn active_windows_bangla() -> Option<bool> {
        None
    }

    pub(super) fn switch_language(_to_bangla: bool, _bangla_locale: i32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bangla_locales_map_to_their_windows_layout_ids() {
        assert_eq!(bangla_klid(0), "00000449");
        assert_eq!(bangla_klid(1), "00000845");
        assert_eq!(bangla_klid(2), "0000044D");
        assert_eq!(bangla_klid(99), "00000845");
    }

    #[test]
    fn bangla_layout_handles_are_recognised() {
        assert!(is_bangla_hkl(0x0409_0845));
        assert!(is_bangla_hkl(0x0409_0449));
        assert!(is_bangla_hkl(0x0409_044D));
        assert!(!is_bangla_hkl(0x0409_0409));
        assert!(!is_bangla_hkl(0));
    }

    #[test]
    fn follower_adopts_only_a_stable_different_language() {
        let start = Instant::now();
        let mut follower = LocaleFollower::default();
        // A differing reading starts a candidate but is not adopted yet.
        assert_eq!(follower.observe(Some(false), true, start), None);
        assert_eq!(
            follower.observe(
                Some(false),
                true,
                start + OBSERVE_STABLE - Duration::from_millis(1)
            ),
            None
        );
        // Once stable, it is reported once.
        assert_eq!(
            follower.observe(Some(false), true, start + OBSERVE_STABLE),
            Some(false)
        );
        // Matching reports never change the bar.
        assert_eq!(
            follower.observe(Some(false), false, start + OBSERVE_STABLE),
            None
        );
        assert_eq!(
            follower.observe(Some(true), false, start + OBSERVE_STABLE),
            None
        );
    }

    #[test]
    fn follower_ignores_reports_while_a_switch_settles() {
        let start = Instant::now();
        let mut follower = LocaleFollower::default();
        follower.suppress(start);
        assert_eq!(
            follower.observe(
                Some(false),
                true,
                start + SWITCH_SETTLE - Duration::from_millis(1)
            ),
            None
        );
        // After the settle time the observation still has to be stable.
        let after = start + SWITCH_SETTLE;
        assert_eq!(follower.observe(Some(false), true, after), None);
        assert_eq!(
            follower.observe(Some(false), true, after + OBSERVE_STABLE),
            Some(false)
        );
    }

    #[test]
    fn follower_discards_an_unstable_or_missing_observation() {
        let start = Instant::now();
        let mut follower = LocaleFollower::default();
        assert_eq!(follower.observe(Some(false), true, start), None);
        // Matching the current mode clears the candidate.
        assert_eq!(
            follower.observe(Some(true), true, start + Duration::from_millis(20)),
            None
        );
        assert_eq!(
            follower.observe(Some(false), true, start + Duration::from_millis(40)),
            None
        );
        // No foreground application resets the candidate as well.
        assert_eq!(
            follower.observe(None, true, start + Duration::from_millis(60)),
            None
        );
        assert_eq!(
            follower.observe(Some(false), true, start + Duration::from_millis(80)),
            None
        );
        assert_eq!(
            follower.observe(
                Some(false),
                true,
                start + Duration::from_millis(80) + OBSERVE_STABLE
            ),
            Some(false)
        );
    }
}
