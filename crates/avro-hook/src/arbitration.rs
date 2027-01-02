//! The double-typing-free decision table shared by the hook runtime.
//!
//! Two input backends can see the same physical key: the host's TSF text
//! service runs inside the focused application, while the low-level hook runs
//! before the key is dispatched. Exactly one of them may translate a key.
//! [`decide`] is the pure function that picks the owner from the configured
//! [`InputBackendMode`] and a small observation of the foreground. A Windows
//! hook can only yield to TSF safely when an Avro TSF context is really active
//! there: the class is registered, the config enables the Avro profile, the
//! foreground process has the TSF DLL loaded, and the focused thread is on the
//! Bengali (`bn-BD`) layout that hosts the profile.
//!
//! Global hotkeys are the other owner: the Top Bar registers them with
//! `RegisterHotKey`, so the hook must pass those keys through untouched even
//! when it is otherwise translating.

use avro_config::{AvroConfig, InputBackendMode};
use avro_core::Modifiers;

/// Language id of Bengali (Bangladesh): the language the Avro TSF profile is
/// registered under.
pub const LANGID_BANGLA: u16 = 0x0845;

/// What the hook knows about the focused window at the moment of a key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Environment {
    /// The Avro TSF text service is registered on this system.
    pub tsf_supported: bool,
    /// The focused foreground window has the Avro TSF DLL loaded and active
    /// for its input thread; keys typed there are already served by TSF.
    pub tsf_focused: bool,
    /// The low-level hook is installed and able to inject input.
    pub hook_available: bool,
}

/// What the hook observed about the focused window, before the config and the
/// arbitration rules are applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Foreground {
    /// The Avro TSF COM class is registered for the current user.
    pub tsf_registered: bool,
    /// The foreground process has the Avro TSF DLL loaded.
    pub tsf_loaded: bool,
    /// The focused thread's keyboard layout is Bengali (`bn-BD`).
    pub bangla_layout: bool,
}

/// Whether a keyboard layout handle belongs to Bengali (Bangladesh).
///
/// A Windows keyboard layout handle carries its language id in the low word;
/// the high word is the device handle. Avro's TSF profile exists only under
/// `bn-BD` (`0x0845`), so Auto arbitration yields on a `bn-BD` layout and never
/// on the native US layout.
#[must_use]
pub fn layout_is_bangla(hkl: isize) -> bool {
    (hkl as usize & 0xFFFF) as u16 == LANGID_BANGLA
}

/// Whether the configuration enables the Avro TSF language profile.
///
/// The single Bangla TSF profile is registered while any of the legacy profile
/// switches (`phonetic`, `fixed`, `ansi`) is on. `HookOnly` never enables a
/// profile, so Auto must keep handling keys even on a `bn-BD` layout. `Auto`
/// and `TsfOnly` follow the enabled-profile set.
#[must_use]
pub fn tsf_profile_enabled(config: &AvroConfig) -> bool {
    let profiles = config.enabled_profiles;
    (profiles.phonetic || profiles.fixed || profiles.ansi)
        && config.general.input_backend_mode != InputBackendMode::HookOnly
}

/// Builds the arbitration [`Environment`] from the loaded config and a
/// foreground observation.
///
/// Auto yields to TSF only when every Avro TSF condition holds: the class is
/// registered, the config enables the Avro profile, the foreground process has
/// the TSF DLL loaded, and the focused thread is on the `bn-BD` layout. Any
/// other foreground falls back to the hook. The caller asks only while the hook
/// is installed, so `hook_available` is always true here.
#[must_use]
pub fn environment_from(config: &AvroConfig, foreground: Foreground) -> Environment {
    Environment {
        tsf_supported: foreground.tsf_registered && tsf_profile_enabled(config),
        tsf_focused: foreground.tsf_loaded && foreground.bangla_layout,
        hook_available: true,
    }
}

/// Who owns the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Leave the key for the host's TSF text service: the hook must not
    /// process or swallow it.
    YieldToTsf,
    /// Translate and inject in the hook, swallowing the original key.
    HandleInHook,
    /// Leave the key completely alone: no backend owns it.
    PassThrough,
}

/// Decides whether the hook may process a key for this mode and foreground.
///
/// Rules:
/// * `ForceTsf` always yields to TSF, even if TSF is not registered.
/// * `ForceLowLevelHook` always handles in the hook when the hook is
///   available, ignoring TSF; swallowing the original key prevents double
///   processing.
/// * `AutoTsfWithHookFallback` yields only when TSF is both supported and
///   focused in the foreground; otherwise it falls back to the hook, and when
///   neither is available it passes the key through.
#[must_use]
pub fn decide(mode: InputBackendMode, env: &Environment) -> Decision {
    match mode {
        InputBackendMode::ForceTsf => Decision::YieldToTsf,
        InputBackendMode::ForceLowLevelHook => {
            if env.hook_available {
                Decision::HandleInHook
            } else {
                Decision::PassThrough
            }
        }
        InputBackendMode::AutoTsfWithHookFallback => {
            if env.tsf_supported && env.tsf_focused {
                Decision::YieldToTsf
            } else if env.hook_available {
                Decision::HandleInHook
            } else {
                Decision::PassThrough
            }
        }
    }
}

/// Whether the key with held modifiers is a shell or application shortcut
/// the hook must never consume.
///
/// Ctrl, Alt and the Windows key belong to shortcuts and menus (AltGr arrives
/// as Ctrl+Alt, which the engine handles separately as text). Letting these
/// through means shortcuts like Ctrl+C and Alt+Tab keep working while the
/// hook is active.
#[must_use]
pub fn is_modified_shortcut(modifiers: Modifiers) -> bool {
    modifiers.ctrl || modifiers.alt || modifiers.win
}

/// Whether the held modifiers make a plain Ctrl chord: Ctrl without Alt (AltGr
/// is Ctrl+Alt) and without the Windows key.
///
/// Such a chord is an application shortcut (`Ctrl+A`, `Ctrl+C`, `Ctrl+V`,
/// `Ctrl+Backspace`, …). The hook must pass it through untouched: never route
/// it to layout conversion, never swallow it and never inject a character
/// event for it.
#[must_use]
pub fn is_plain_ctrl_chord(modifiers: Modifiers) -> bool {
    modifiers.ctrl && !modifiers.alt && !modifiers.win
}

/// Whether `vk` is claimed by a configured global hotkey.
///
/// `binding` is a hotkey string in the settings format (`F9`, `CTRL+ALT+L`);
/// an empty or unparseable binding claims nothing. Matching requires the exact
/// modifier set, so `F9` does not claim Shift+F9 and `CTRL+ALT+L` does not
/// claim Ctrl+L.
#[must_use]
pub fn hotkey_matches(binding: &str, vk: u32, modifiers: &Modifiers) -> bool {
    let binding = binding.trim();
    if binding.is_empty() {
        return false;
    }
    let mut want_shift = false;
    let mut want_ctrl = false;
    let mut want_alt = false;
    let mut want_win = false;
    let mut key: Option<&str> = None;
    for raw in binding.split('+') {
        let part = raw.trim();
        if part.is_empty() {
            return false;
        }
        match part.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => want_ctrl = true,
            "ALT" => want_alt = true,
            "SHIFT" => want_shift = true,
            "WIN" | "WINDOWS" => want_win = true,
            _ => {
                if key.is_some() {
                    return false;
                }
                key = Some(part);
            }
        }
    }
    let Some(key) = key else {
        return false;
    };
    modifiers.ctrl == want_ctrl
        && modifiers.alt == want_alt
        && modifiers.shift == want_shift
        && modifiers.win == want_win
        && virtual_key_for(key) == Some(vk)
}

/// Whether any configured global hotkey claims this key chord.
#[must_use]
pub fn global_hotkey_claims(config: &AvroConfig, vk: u32, modifiers: &Modifiers) -> bool {
    let bindings = [
        &config.hotkeys.toggle_keyboard_mode,
        &config.hotkeys.switch_layout_next,
        &config.hotkeys.switch_layout_previous,
        &config.hotkeys.toggle_output_mode,
        &config.hotkeys.show_hide_top_bar,
        &config.hotkeys.open_settings,
        &config.hotkeys.spell_checker,
        &config.hotkeys.text_converter,
    ];
    bindings
        .iter()
        .any(|binding| hotkey_matches(binding, vk, modifiers))
        || (config.output.ctrl_alt_v_unicode && hotkey_matches("CTRL+ALT+V", vk, modifiers))
        || (config.output.ctrl_alt_b_ansi && hotkey_matches("CTRL+ALT+B", vk, modifiers))
}

/// Maps a hotkey key token to a Win32 virtual-key code.
fn virtual_key_for(token: &str) -> Option<u32> {
    let upper = token.trim().to_ascii_uppercase();
    let bytes = upper.as_bytes();
    if bytes.len() == 1 {
        let ch = bytes[0];
        if ch.is_ascii_uppercase() {
            return Some(u32::from(ch));
        }
        if ch.is_ascii_digit() {
            return Some(u32::from(ch));
        }
    }
    if let Some(rest) = upper.strip_prefix('F')
        && let Ok(number) = rest.parse::<u32>()
        && (1..=24).contains(&number)
    {
        return Some(0x70 + number - 1);
    }
    let code = match upper.as_str() {
        "SPACE" => 0x20,
        "TAB" => 0x09,
        "ENTER" | "RETURN" => 0x0D,
        "ESC" | "ESCAPE" => 0x1B,
        "BACKSPACE" | "BACK" => 0x08,
        "DELETE" | "DEL" => 0x2E,
        "INSERT" | "INS" => 0x2D,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "SEMICOLON" => 0xBA,
        "EQUALS" | "PLUS" => 0xBB,
        "COMMA" => 0xBC,
        "MINUS" | "DASH" => 0xBD,
        "PERIOD" | "DOT" => 0xBE,
        "SLASH" => 0xBF,
        "BACKTICK" | "TILDE" => 0xC0,
        "LBRACKET" | "BRACKETLEFT" => 0xDB,
        "BACKSLASH" => 0xDC,
        "RBRACKET" | "BRACKETRIGHT" => 0xDD,
        "QUOTE" | "APOSTROPHE" => 0xDE,
        _ => return None,
    };
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(tsf_supported: bool, tsf_focused: bool, hook_available: bool) -> Environment {
        Environment {
            tsf_supported,
            tsf_focused,
            hook_available,
        }
    }

    #[test]
    fn auto_yields_when_tsf_is_supported_and_focused() {
        let decision = decide(
            InputBackendMode::AutoTsfWithHookFallback,
            &env(true, true, true),
        );
        assert_eq!(decision, Decision::YieldToTsf);
    }

    #[test]
    fn auto_falls_back_to_the_hook_for_a_non_tsf_window() {
        let decision = decide(
            InputBackendMode::AutoTsfWithHookFallback,
            &env(true, false, true),
        );
        assert_eq!(decision, Decision::HandleInHook);
    }

    #[test]
    fn auto_falls_back_to_the_hook_when_tsf_is_not_registered() {
        let decision = decide(
            InputBackendMode::AutoTsfWithHookFallback,
            &env(false, true, true),
        );
        assert_eq!(decision, Decision::HandleInHook);
    }

    #[test]
    fn auto_prefers_tsf_over_the_hook_and_never_does_both() {
        // Focused TSF means the hook yields; the same environment with focus
        // lost means the hook handles. There is no state that returns an
        // "handle and also let TSF process" answer.
        for tsf_supported in [false, true] {
            for tsf_focused in [false, true] {
                for hook_available in [false, true] {
                    let decision = decide(
                        InputBackendMode::AutoTsfWithHookFallback,
                        &env(tsf_supported, tsf_focused, hook_available),
                    );
                    let expected = if tsf_supported && tsf_focused {
                        Decision::YieldToTsf
                    } else if hook_available {
                        Decision::HandleInHook
                    } else {
                        Decision::PassThrough
                    };
                    assert_eq!(decision, expected);
                }
            }
        }
    }

    #[test]
    fn auto_passes_through_when_neither_backend_is_available() {
        let decision = decide(
            InputBackendMode::AutoTsfWithHookFallback,
            &env(false, false, false),
        );
        assert_eq!(decision, Decision::PassThrough);
    }

    #[test]
    fn force_tsf_always_yields() {
        for observation in [
            env(true, true, true),
            env(true, false, true),
            env(false, false, false),
        ] {
            assert_eq!(
                decide(InputBackendMode::ForceTsf, &observation),
                Decision::YieldToTsf
            );
        }
    }

    #[test]
    fn force_hook_handles_even_when_tsf_is_focused() {
        assert_eq!(
            decide(InputBackendMode::ForceLowLevelHook, &env(true, true, true)),
            Decision::HandleInHook
        );
        assert_eq!(
            decide(InputBackendMode::ForceLowLevelHook, &env(true, true, false)),
            Decision::PassThrough
        );
    }

    #[test]
    fn modified_chords_are_left_for_shortcuts() {
        assert!(is_modified_shortcut(Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }));
        assert!(is_modified_shortcut(Modifiers {
            alt: true,
            ..Modifiers::default()
        }));
        assert!(is_modified_shortcut(Modifiers {
            win: true,
            ..Modifiers::default()
        }));
        assert!(!is_modified_shortcut(Modifiers::default()));
        assert!(!is_modified_shortcut(Modifiers {
            shift: true,
            ..Modifiers::default()
        }));
    }

    fn modifiers(ctrl: bool, alt: bool, shift: bool, win: bool) -> Modifiers {
        Modifiers {
            ctrl,
            alt,
            shift,
            win,
            caps_lock: false,
        }
    }

    #[test]
    fn default_hotkeys_are_recognised() {
        assert!(hotkey_matches(
            "F9",
            0x78,
            &modifiers(false, false, false, false)
        ));
        assert!(hotkey_matches(
            "F8",
            0x77,
            &modifiers(false, false, false, false)
        ));
        assert!(hotkey_matches(
            "F7",
            0x76,
            &modifiers(false, false, false, false)
        ));
        assert!(hotkey_matches(
            "CTRL+ALT+L",
            0x4C,
            &modifiers(true, true, false, false)
        ));
        assert!(hotkey_matches(
            "CTRL+ALT+T",
            0x54,
            &modifiers(true, true, false, false)
        ));
    }

    #[test]
    fn hotkey_matching_requires_the_exact_modifier_set() {
        assert!(!hotkey_matches(
            "F9",
            0x78,
            &modifiers(false, false, true, false)
        ));
        assert!(!hotkey_matches(
            "CTRL+ALT+L",
            0x4C,
            &modifiers(true, false, false, false)
        ));
        assert!(!hotkey_matches(
            "CTRL+ALT+L",
            0x4C,
            &modifiers(true, true, true, false)
        ));
    }

    #[test]
    fn an_empty_or_unknown_binding_claims_nothing() {
        assert!(!hotkey_matches("", 0x78, &Modifiers::default()));
        assert!(!hotkey_matches("NOTAKEY", 0x78, &Modifiers::default()));
        assert!(!hotkey_matches(
            "CTRL+",
            0x41,
            &modifiers(true, false, false, false)
        ));
    }

    #[test]
    fn the_default_config_claims_f9_f8_f7_and_both_ctrl_alt_hotkeys() {
        let config = AvroConfig::default();
        assert!(global_hotkey_claims(
            &config,
            0x78,
            &modifiers(false, false, false, false)
        ));
        assert!(global_hotkey_claims(
            &config,
            0x4C,
            &modifiers(true, true, false, false)
        ));
        assert!(global_hotkey_claims(
            &config,
            0x54,
            &modifiers(true, true, false, false)
        ));
        assert!(!global_hotkey_claims(
            &config,
            0x4B,
            &modifiers(false, false, false, false)
        ));
    }

    #[test]
    fn ctrl_alt_v_and_b_are_claimed_only_when_enabled() {
        let mut config = AvroConfig::default();
        assert!(config.output.ctrl_alt_v_unicode);
        assert!(config.output.ctrl_alt_b_ansi);
        assert!(global_hotkey_claims(
            &config,
            0x56,
            &modifiers(true, true, false, false)
        ));
        assert!(global_hotkey_claims(
            &config,
            0x42,
            &modifiers(true, true, false, false)
        ));

        config.output.ctrl_alt_v_unicode = false;
        config.output.ctrl_alt_b_ansi = false;
        assert!(!global_hotkey_claims(
            &config,
            0x56,
            &modifiers(true, true, false, false)
        ));
        assert!(!global_hotkey_claims(
            &config,
            0x42,
            &modifiers(true, true, false, false)
        ));

        config.output.ctrl_alt_b_ansi = true;
        assert!(global_hotkey_claims(
            &config,
            0x42,
            &modifiers(true, true, false, false)
        ));
    }

    #[test]
    fn a_layout_is_bangla_only_when_its_low_word_is_bengali() {
        // The `bn-BD` substitute layout: the high word is the device handle and
        // the low word is the language id `0x0845`.
        assert!(layout_is_bangla(0x0409_0845));
        assert!(layout_is_bangla(0x0000_0845));
        // Native US, a swapped word order and "no layout" all fall back to the
        // hook.
        assert!(!layout_is_bangla(0x0409_0409));
        assert!(!layout_is_bangla(0x0845_0409));
        assert!(!layout_is_bangla(0));
    }

    #[test]
    fn the_tsf_profile_is_enabled_by_any_profile_unless_hook_only() {
        let mut config = AvroConfig::default();
        assert!(tsf_profile_enabled(&config));

        // Any one enabled profile keeps the single Bangla profile alive.
        for keep in ["phonetic", "fixed", "ansi"] {
            let mut config = AvroConfig::default();
            config.enabled_profiles.phonetic = keep == "phonetic";
            config.enabled_profiles.fixed = keep == "fixed";
            config.enabled_profiles.ansi = keep == "ansi";
            assert!(tsf_profile_enabled(&config), "{keep} alone enables TSF");
        }

        // No enabled profile means no Avro TSF context to yield to.
        config.enabled_profiles.phonetic = false;
        config.enabled_profiles.fixed = false;
        config.enabled_profiles.ansi = false;
        assert!(!tsf_profile_enabled(&config));

        // HookOnly never enables a profile, whatever the profile switches say.
        let mut hook_only = AvroConfig::default();
        hook_only.general.input_backend_mode = InputBackendMode::HookOnly;
        assert!(!tsf_profile_enabled(&hook_only));

        // Auto and TsfOnly follow the enabled-profile set.
        let mut auto = AvroConfig::default();
        auto.general.input_backend_mode = InputBackendMode::Auto;
        auto.enabled_profiles.phonetic = false;
        auto.enabled_profiles.fixed = false;
        auto.enabled_profiles.ansi = true;
        assert!(tsf_profile_enabled(&auto));
        auto.general.input_backend_mode = InputBackendMode::TsfOnly;
        assert!(tsf_profile_enabled(&auto));
    }

    #[test]
    fn auto_yields_only_when_every_tsf_condition_holds() {
        let config = AvroConfig::default();
        for registered in [false, true] {
            for loaded in [false, true] {
                for bangla in [false, true] {
                    let foreground = Foreground {
                        tsf_registered: registered,
                        tsf_loaded: loaded,
                        bangla_layout: bangla,
                    };
                    let environment = environment_from(&config, foreground);
                    let expected = if registered && loaded && bangla {
                        Decision::YieldToTsf
                    } else {
                        Decision::HandleInHook
                    };
                    assert_eq!(
                        decide(InputBackendMode::Auto, &environment),
                        expected,
                        "registered={registered} loaded={loaded} bangla={bangla}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_disabled_profile_or_hook_only_keeps_keys_in_the_hook() {
        let active = Foreground {
            tsf_registered: true,
            tsf_loaded: true,
            bangla_layout: true,
        };

        // TSF is fully active in the foreground but the user disabled every
        // Avro profile: Auto must handle in the hook.
        let mut config = AvroConfig::default();
        config.enabled_profiles.phonetic = false;
        config.enabled_profiles.fixed = false;
        config.enabled_profiles.ansi = false;
        let environment = environment_from(&config, active);
        assert_eq!(
            decide(InputBackendMode::Auto, &environment),
            Decision::HandleInHook
        );

        // HookOnly ignores an otherwise valid TSF context.
        let mut hook_only = AvroConfig::default();
        hook_only.general.input_backend_mode = InputBackendMode::HookOnly;
        let environment = environment_from(&hook_only, active);
        assert_eq!(
            decide(InputBackendMode::HookOnly, &environment),
            Decision::HandleInHook
        );

        // TsfOnly always yields, even with nothing registered.
        let environment = environment_from(&AvroConfig::default(), Foreground::default());
        assert_eq!(
            decide(InputBackendMode::TsfOnly, &environment),
            Decision::YieldToTsf
        );
    }

    #[test]
    fn ansi_output_is_not_forced_to_the_hook() {
        // ANSI output is served by TSF as well; the hook must follow the
        // configured engine preference instead of forcing HookOnly for ANSI.
        let mut config = AvroConfig::default();
        config.output.output_mode = avro_config::OutputMode::Ansi;
        let active = Foreground {
            tsf_registered: true,
            tsf_loaded: true,
            bangla_layout: true,
        };
        assert!(tsf_profile_enabled(&config));
        let environment = environment_from(&config, active);
        assert_eq!(
            decide(InputBackendMode::Auto, &environment),
            Decision::YieldToTsf
        );
        assert_eq!(
            decide(InputBackendMode::TsfOnly, &environment),
            Decision::YieldToTsf
        );
        assert_eq!(
            decide(InputBackendMode::HookOnly, &environment),
            Decision::HandleInHook
        );
    }
}
