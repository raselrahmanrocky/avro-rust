//! Keeps the Top Bar's Bangla/English mode and the Windows input language in
//! step.
//!
//! The Windows taskbar indicator and the language each application types in are
//! owned by the Text Services Framework, not by Avro. Two directions exist:
//!
//! * **Avro to Windows:** [`switch_windows_input_language`] selects the Avro
//!   Bengali text-service profile through `ITfInputProcessorProfileMgr` for
//!   Bangla, and the genuine native US keyboard layout for English, ignoring
//!   third-party layouts registered under the same languages. When the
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

/// The keyboard layout id (KLID) for the unified Bangla (Bangladesh) locale.
pub const BANGLA_KLID: &str = "00000845";

/// Whether an input-language id names Bangla (Bangladesh).
fn is_bangla_langid(langid: u16) -> bool {
    langid == 0x0845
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
/// `to_bangla` selects the Avro Bangla (Bangladesh) profile; `false` selects
/// the installed English layout.
/// Returns whether a TSF activation or a language-change request was sent.
pub fn switch_windows_input_language(to_bangla: bool) -> bool {
    imp::switch_language(to_bangla)
}

/// Switches the foreground application to one of the registered Windows
/// profiles or the native US keyboard layout.
///
/// Returns whether a TSF activation or a language-change request was sent.
pub fn switch_windows_profile(kind: avro_ipc::WindowsProfileKind) -> bool {
    imp::switch_profile(kind)
}

/// Synchronizes the foreground window's input language, keyboard layout and
/// TSF profile with the requested target.
///
/// This is the dedicated foreground switch: it posts a language-change
/// request, attaches to the foreground input thread to activate the target
/// layout, and then activates or deactivates Avro's TSF profile.
#[cfg(windows)]
pub fn sync_foreground_input_locale(
    target_hkl: windows::Win32::UI::Input::KeyboardAndMouse::HKL,
    is_bangla_tsf: bool,
) {
    imp::sync_foreground_input_locale(target_hkl, is_bangla_tsf);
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

    use avro_ipc::WindowsProfileKind;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        ACTIVATE_KEYBOARD_LAYOUT_FLAGS, ActivateKeyboardLayout, GetKeyboardLayout,
        GetKeyboardLayoutList, HKL, KLF_SETFORPROCESS, LoadKeyboardLayoutW,
    };
    use windows::Win32::UI::TextServices::{
        CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
        TF_INPUTPROCESSORPROFILE, TF_IPPMF_FORPROCESS, TF_IPPMF_FORSESSION,
        TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
        PostMessageW, WM_INPUTLANGCHANGEREQUEST,
    };
    use windows::core::{GUID, IUnknown, PCWSTR};

    /// The Avro text service's class and single Bangla profile identifiers.
    const AVRO_CLSID: GUID = GUID::from_u128(0x7c0a_4b9e_2d61_4f8a_9b3e_5a1d_8c7f_2e40);
    const AVRO_PROFILE: GUID = GUID::from_u128(0xa3e1_d6b2_8c4f_4f0a_b7d2_1e9c_6a5f_3b21);
    /// Bengali (Bangladesh), the language id the Avro profile is registered
    /// under.
    const BANGLA_LANGID: u16 = 0x0845;
    const ENGLISH_LANGID: u16 = 0x0409;
    const ENGLISH_KLID: &str = "00000409";
    const NATIVE_US_HKL: usize = 0x0409_0409;
    const BANGLA_SUBSTITUTE_HKL: usize = 0x0409_0845;
    const ACTIVATION_FLAGS: u32 = TF_IPPMF_FORPROCESS | TF_IPPMF_FORSESSION;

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

    fn hkl_value(hkl: HKL) -> usize {
        hkl.0 as usize
    }

    fn is_avro_profile(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
        profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && profile.clsid == AVRO_CLSID
    }

    fn is_native_us_keyboard(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
        profile.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT
            && profile.langid == ENGLISH_LANGID
            && profile.clsid == GUID::zeroed()
            && hkl_value(profile.hkl) == NATIVE_US_HKL
    }

    fn is_standard_os_layout(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
        if profile.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT || profile.clsid != GUID::zeroed()
        {
            return false;
        }
        let value = hkl_value(profile.hkl);
        let language = value & 0xFFFF;
        language != 0 && language == (value >> 16) & 0xFFFF
    }

    /// Finds the genuine native US keyboard profile, falling back to the first
    /// standard OS layout under `en-US` when native US is not installed.
    fn find_native_us_keyboard(
        manager: &ITfInputProcessorProfileMgr,
    ) -> Option<TF_INPUTPROCESSORPROFILE> {
        // SAFETY: the manager is live; enumeration asks for the en-US list.
        let profiles = unsafe { manager.EnumProfiles(ENGLISH_LANGID) }.ok()?;
        let mut fallback = None;
        loop {
            let mut entries = [TF_INPUTPROCESSORPROFILE::default()];
            let mut fetched = 0_u32;
            // SAFETY: `entries` is writable for its whole length and `fetched`
            // is a live out-pointer.
            let result = unsafe { profiles.Next(&mut entries, &raw mut fetched) };
            if result.is_err() || fetched == 0 {
                break;
            }
            let profile = entries[0];
            if is_native_us_keyboard(&profile) {
                return Some(profile);
            }
            if fallback.is_none() && is_standard_os_layout(&profile) {
                fallback = Some(profile);
            }
        }
        fallback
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

    fn installed_standard_hkl(langid: u16) -> Option<HKL> {
        // SAFETY: a null list asks for the number of layouts.
        let count = unsafe { GetKeyboardLayoutList(None) };
        if count <= 0 {
            return None;
        }
        let mut layouts = vec![HKL::default(); usize::try_from(count).unwrap_or(0)];
        // SAFETY: the buffer holds `layouts.len()` entries.
        let filled = unsafe { GetKeyboardLayoutList(Some(layouts.as_mut_slice())) };
        let filled = usize::try_from(filled).unwrap_or(0).min(layouts.len());
        layouts[..filled].iter().copied().find(|hkl| {
            let value = hkl_value(*hkl);
            (value & 0xFFFF) as u16 == langid && (value & 0xFFFF) == (value >> 16) & 0xFFFF
        })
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
                WPARAM(1),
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

    pub(super) fn switch_language(to_bangla: bool) -> bool {
        if to_bangla {
            switch_profile(WindowsProfileKind::AvroBangla)
        } else {
            switch_profile(WindowsProfileKind::SystemEnglish)
        }
    }

    fn activate_tip_profile(
        manager: &ITfInputProcessorProfileMgr,
        langid: u16,
        guid: GUID,
    ) -> bool {
        let clsid = AVRO_CLSID;
        // SAFETY: the manager is live and the identifiers are the exact
        // profile this service registered.
        let result = unsafe {
            manager.ActivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                langid,
                &raw const clsid,
                &raw const guid,
                HKL::default(),
                ACTIVATION_FLAGS,
            )
        };
        result.is_ok()
    }

    fn activate_tsf_bangla_profile(manager: &ITfInputProcessorProfileMgr) -> bool {
        activate_tip_profile(manager, BANGLA_LANGID, AVRO_PROFILE)
    }

    fn deactivate_tsf_bangla_profile(manager: &ITfInputProcessorProfileMgr) -> bool {
        let mut changed = false;
        if let Some(active) = active_profile(manager)
            && is_avro_profile(&active)
        {
            changed |= deactivate_profile(manager, active.langid, active.guidProfile);
        }
        if let Some(profile) = find_native_us_keyboard(manager) {
            // SAFETY: the manager is live and the fields come from the exact
            // native US keyboard profile record.
            if unsafe {
                manager
                    .ActivateProfile(
                        profile.dwProfileType,
                        profile.langid,
                        &raw const profile.clsid,
                        &raw const profile.guidProfile,
                        profile.hkl,
                        ACTIVATION_FLAGS,
                    )
                    .is_ok()
            } {
                changed = true;
            }
        }
        changed
    }

    fn sync_tsf_profile(
        manager: Option<&ITfInputProcessorProfileMgr>,
        is_bangla_tsf: bool,
    ) -> bool {
        let Some(manager) = manager else {
            return false;
        };
        if is_bangla_tsf {
            activate_tsf_bangla_profile(manager)
        } else {
            deactivate_tsf_bangla_profile(manager)
        }
    }

    fn active_profile(manager: &ITfInputProcessorProfileMgr) -> Option<TF_INPUTPROCESSORPROFILE> {
        let mut profile = TF_INPUTPROCESSORPROFILE::default();
        // SAFETY: the manager is live and the output record is writable.
        unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }
            .ok()
            .map(|()| profile)
    }

    fn deactivate_profile(manager: &ITfInputProcessorProfileMgr, langid: u16, guid: GUID) -> bool {
        let clsid = AVRO_CLSID;
        // SAFETY: the manager is live and the identifiers are the exact
        // profile read from the manager.
        unsafe {
            manager
                .DeactivateProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    langid,
                    &raw const clsid,
                    &raw const guid,
                    HKL::default(),
                    ACTIVATION_FLAGS,
                )
                .is_ok()
        }
    }

    fn sync_window_input_locale(
        window: HWND,
        target_hkl: HKL,
        is_bangla_tsf: bool,
        manager: Option<&ITfInputProcessorProfileMgr>,
    ) -> bool {
        let mut changed = post_language(window, target_hkl);
        // SAFETY: `window` is a live foreground app window; its thread id and
        // the current thread id are valid for the input-attachment calls.
        let window_thread = unsafe { GetWindowThreadProcessId(window, None) };
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let current_thread = unsafe { GetCurrentThreadId() };
        if window_thread != 0 && window_thread != current_thread {
            // SAFETY: attaching our UI thread to the target input queue lets
            // `ActivateKeyboardLayout` move the target thread's layout.
            let attached =
                unsafe { AttachThreadInput(current_thread, window_thread, true).as_bool() };
            if unsafe { ActivateKeyboardLayout(target_hkl, KLF_SETFORPROCESS) }.is_ok() {
                changed = true;
            }
            if attached {
                // SAFETY: balanced with the successful attach above.
                let _ = unsafe { AttachThreadInput(current_thread, window_thread, false) };
            }
        } else if unsafe { ActivateKeyboardLayout(target_hkl, KLF_SETFORPROCESS) }.is_ok() {
            changed = true;
        }
        changed |= sync_tsf_profile(manager, is_bangla_tsf);
        changed
    }

    pub(super) fn sync_foreground_input_locale(target_hkl: HKL, is_bangla_tsf: bool) {
        // SAFETY: `GetForegroundWindow` has no preconditions.
        let window = unsafe { GetForegroundWindow() };
        if window.0.is_null() {
            return;
        }
        let _com = Com::init();
        let manager = _com.as_ref().and_then(|_| profile_manager());
        let _ = sync_window_input_locale(window, target_hkl, is_bangla_tsf, manager.as_ref());
    }

    pub(super) fn switch_profile(kind: WindowsProfileKind) -> bool {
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

        match kind {
            WindowsProfileKind::AvroBangla => {
                let target_hkl = layout_hkl(super::BANGLA_KLID, BANGLA_LANGID)
                    .unwrap_or(HKL(BANGLA_SUBSTITUTE_HKL as *mut c_void));
                sync_window_input_locale(window, target_hkl, true, manager.as_ref())
            }
            WindowsProfileKind::SystemEnglish => {
                let target_hkl = manager
                    .as_ref()
                    .and_then(find_native_us_keyboard)
                    .map(|profile| profile.hkl)
                    .or_else(|| installed_standard_hkl(ENGLISH_LANGID))
                    .or_else(|| load_layout(ENGLISH_KLID, ENGLISH_LANGID))
                    .unwrap_or(HKL(NATIVE_US_HKL as *mut c_void));
                sync_window_input_locale(window, target_hkl, false, manager.as_ref())
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn active_windows_bangla() -> Option<bool> {
        None
    }

    pub(super) fn switch_language(_to_bangla: bool) -> bool {
        false
    }

    pub(super) fn switch_profile(_kind: avro_ipc::WindowsProfileKind) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bangla_klid_is_fixed_to_bangladesh() {
        assert_eq!(BANGLA_KLID, "00000845");
    }

    #[test]
    fn bangla_layout_handles_are_recognised() {
        assert!(is_bangla_hkl(0x0409_0845));
        assert!(!is_bangla_hkl(0x0409_0449));
        assert!(!is_bangla_hkl(0x0409_044D));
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
