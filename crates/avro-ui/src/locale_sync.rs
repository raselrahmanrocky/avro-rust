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

/// Switches the foreground application to one of the registered Windows
/// profiles or the native US keyboard layout.
///
/// Returns whether a TSF activation or a language-change request was sent.
pub fn switch_windows_profile(kind: avro_ipc::WindowsProfileKind, bangla_locale: i32) -> bool {
    imp::switch_profile(kind, bangla_locale)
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
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use avro_ipc::WindowsProfileKind;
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
        CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
        TF_INPUTPROCESSORPROFILE, TF_IPPMF_FORPROCESS, TF_IPPMF_FORSESSION,
        TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
        WM_INPUTLANGCHANGEREQUEST,
    };
    use windows::core::{GUID, IUnknown, PCWSTR};

    /// The Avro text service's class and profile identifiers.
    const AVRO_CLSID: GUID = GUID::from_u128(0x7c0a_4b9e_2d61_4f8a_9b3e_5a1d_8c7f_2e40);
    const AVRO_PROFILE: GUID = GUID::from_u128(0xa3e1_d6b2_8c4f_4f0a_b7d2_1e9c_6a5f_3b21);
    const AVRO_FIXED_PROFILE: GUID = GUID::from_u128(0xb4f2_e7c3_9d50_4a1b_8c6e_2f0d_7b6a_4c32);
    const AVRO_ANSI_PROFILE: GUID = GUID::from_u128(0xc5a3_f8d4_ae61_4b2c_9d7f_3a1e_8c7b_5d43);
    /// Bengali (Bangladesh), the language id the Avro profiles are registered
    /// under.
    const BANGLA_LANGID: u16 = 0x0845;
    const ENGLISH_LANGID: u16 = 0x0409;
    const ENGLISH_KLID: &str = "00000409";
    const NATIVE_US_HKL: usize = 0x0409_0409;
    const ACTIVATION_FLAGS: u32 = TF_IPPMF_FORPROCESS | TF_IPPMF_FORSESSION;
    /// How long after enabling and listing the ANSI profile Windows takes to
    /// accept its activation from another process.
    const ANSI_ACTIVATION_SETTLE: Duration = Duration::from_millis(700);
    /// Identifies the latest profile switch so a deferred ANSI activation stops
    /// once a newer switch has been requested.
    static SWITCH_GENERATION: AtomicU64 = AtomicU64::new(0);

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

    fn system_english_hkl(manager: Option<&ITfInputProcessorProfileMgr>) -> Option<HKL> {
        if let Some(manager) = manager
            && let Some(profile) = find_native_us_keyboard(manager)
        {
            return Some(profile.hkl);
        }
        installed_standard_hkl(ENGLISH_LANGID).or_else(|| load_layout(ENGLISH_KLID, ENGLISH_LANGID))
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
        if to_bangla {
            switch_profile(WindowsProfileKind::AvroPhonetic, bangla_locale)
        } else {
            switch_profile(WindowsProfileKind::SystemEnglish, bangla_locale)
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

    fn active_profile(manager: &ITfInputProcessorProfileMgr) -> Option<TF_INPUTPROCESSORPROFILE> {
        let mut profile = TF_INPUTPROCESSORPROFILE::default();
        // SAFETY: the manager is live and the output record is writable.
        unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }
            .ok()
            .map(|()| profile)
    }

    fn deactivate_ansi_profile(manager: &ITfInputProcessorProfileMgr) -> bool {
        let clsid = AVRO_CLSID;
        let guid = AVRO_ANSI_PROFILE;
        // SAFETY: the manager is live and the identifiers are the exact ANSI
        // profile this service registered.
        unsafe {
            manager
                .DeactivateProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    ENGLISH_LANGID,
                    &raw const clsid,
                    &raw const guid,
                    HKL::default(),
                    ACTIVATION_FLAGS,
                )
                .is_ok()
        }
    }

    /// Schedules ANSI activation after Windows has accepted the newly listed
    /// profile; an immediate activation is acknowledged before the session sees
    /// it and leaves the foreground application on the previous profile.
    fn schedule_ansi_activation(generation: u64) {
        let _ = std::thread::Builder::new()
            .name(String::from("avro-ansi-switch"))
            .spawn(move || {
                std::thread::sleep(ANSI_ACTIVATION_SETTLE);
                if SWITCH_GENERATION.load(Ordering::SeqCst) != generation {
                    return;
                }
                let Some(_com) = Com::init() else {
                    return;
                };
                let Some(manager) = profile_manager() else {
                    return;
                };
                let _ = activate_tip_profile(&manager, ENGLISH_LANGID, AVRO_ANSI_PROFILE);
            });
    }

    pub(super) fn switch_profile(kind: WindowsProfileKind, bangla_locale: i32) -> bool {
        let generation = SWITCH_GENERATION
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        // Keep the single `en-US` language-list entry unless ANSI is actually
        // selected; default English otherwise shows stacked `ENG / US`.
        if kind != WindowsProfileKind::AvroAnsi {
            let _ = crate::tsf_lifecycle::set_ansi_tip_visible(false);
        }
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
            WindowsProfileKind::AvroPhonetic | WindowsProfileKind::AvroFixed => {
                let klid = super::bangla_klid(bangla_locale);
                let langid = klid_langid(klid);
                let mut changed = false;
                if foreground == target
                    && langid == BANGLA_LANGID
                    && let Some(manager) = manager.as_ref()
                {
                    let guid = if kind == WindowsProfileKind::AvroFixed {
                        AVRO_FIXED_PROFILE
                    } else {
                        AVRO_PROFILE
                    };
                    changed |= activate_tip_profile(manager, BANGLA_LANGID, guid);
                }
                let already_bangla =
                    focused_layout(window).is_some_and(|hkl| super::is_bangla_hkl(hkl.0 as isize));
                if !already_bangla && let Some(hkl) = layout_hkl(klid, langid) {
                    changed |= post_language(window, hkl);
                }
                changed
            }
            WindowsProfileKind::AvroAnsi => {
                let mut changed = false;
                if foreground == target && manager.is_some() {
                    let _ = crate::tsf_lifecycle::set_ansi_tip_visible(true);
                    let _ = crate::tsf_lifecycle::enable_avro_profile(
                        crate::tsf_lifecycle::AvroProfile::Ansi,
                    );
                    changed = true;
                    schedule_ansi_activation(generation);
                }
                if !changed && let Some(hkl) = system_english_hkl(manager.as_ref()) {
                    changed |= post_language(window, hkl);
                }
                changed
            }
            WindowsProfileKind::SystemEnglish => {
                let mut changed = false;
                let mut bridge_switched = false;
                if let Some(manager) = manager.as_ref()
                    && let Some(active) = active_profile(manager)
                    && !is_native_us_keyboard(&active)
                {
                    let active_is_ansi = active.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR
                        && active.langid == ENGLISH_LANGID
                        && active.clsid == AVRO_CLSID
                        && active.guidProfile == AVRO_ANSI_PROFILE;
                    let ready = active_is_ansi
                        || activate_tip_profile(manager, ENGLISH_LANGID, AVRO_ANSI_PROFILE);
                    if ready && deactivate_ansi_profile(manager) {
                        changed = true;
                        bridge_switched = true;
                    }
                }
                if bridge_switched {
                    return changed;
                }
                let mut target_hkl = None;
                if let Some(manager) = manager.as_ref()
                    && let Some(profile) = find_native_us_keyboard(manager)
                {
                    // SAFETY: the manager is live and the fields come from the
                    // exact native US keyboard profile record.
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
                    target_hkl = Some(profile.hkl);
                }
                let Some(hkl) = target_hkl
                    .or_else(|| installed_standard_hkl(ENGLISH_LANGID))
                    .or_else(|| load_layout(ENGLISH_KLID, ENGLISH_LANGID))
                else {
                    return changed;
                };
                // A TIP such as Avro ANSI shares the substitute native US HKL,
                // so the layout alone cannot tell that the TIP is still active.
                let active_is_native = manager.as_ref().is_some_and(|manager| {
                    active_profile(manager).is_some_and(|profile| {
                        is_native_us_keyboard(&profile) && hkl_value(profile.hkl) == hkl_value(hkl)
                    })
                });
                let already_target = active_is_native
                    && focused_layout(window)
                        .is_some_and(|current| hkl_value(current) == hkl_value(hkl));
                if !already_target && post_language(window, hkl) {
                    changed = true;
                }
                changed
            }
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

    pub(super) fn switch_profile(_kind: avro_ipc::WindowsProfileKind, _bangla_locale: i32) -> bool {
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
