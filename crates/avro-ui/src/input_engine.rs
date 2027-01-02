//! Lifecycle of the Windows input backends selected by the engine preference.
//!
//! The Top Bar host is the only process that owns both backends. This module is
//! the single owner of the low-level keyboard hook thread, so the hook can be
//! started and stopped idempotently whenever the preference changes, and it
//! pairs that with the TSF profile reconciliation the preference asks for:
//!
//! * [`InputEnginePreference::TsfOnly`] installs no hook at all and
//!   force-enables Avro's TSF profile.
//! * [`InputEnginePreference::HookOnly`] disables and unregisters every Avro
//!   TSF profile first, switching Windows to the native US keyboard, and then
//!   runs the hook as the only backend.
//! * [`InputEnginePreference::Auto`] reconciles the TSF profile from the
//!   enabled-profiles set and keeps the hook running as the fallback; the hook
//!   yields to an active TSF context through its own arbitration.
//!
//! [`sync_hook`] must only run after the candidate popup host has been
//! installed, because the hook thread publishes its candidate events into that
//! host. The host is installed before startup calls [`sync_hook`].

use std::sync::{Mutex, MutexGuard};

use avro_config::{EnabledProfilesConfig, InputEnginePreference};

/// The single hook thread of the process, if one is currently owned.
static HOOK: Mutex<Option<avro_hook::windows::HookThread>> = Mutex::new(None);

/// Whether the selected engine preference needs the low-level hook thread.
///
/// This is the pure routing decision, kept free of any OS call so unit tests
/// can check it without installing a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookNeed {
    /// The preference is TSF-only: the hook must not be installed.
    NotNeeded,
    /// The preference is Auto (fallback) or hook-only: the hook should run.
    Needed,
}

impl HookNeed {
    /// The hook requirement of `preference`.
    #[must_use]
    pub const fn for_preference(preference: InputEnginePreference) -> Self {
        if preference.hooks_enabled() {
            Self::Needed
        } else {
            Self::NotNeeded
        }
    }
}

impl From<InputEnginePreference> for HookNeed {
    fn from(preference: InputEnginePreference) -> Self {
        Self::for_preference(preference)
    }
}

fn hook_guard() -> MutexGuard<'static, Option<avro_hook::windows::HookThread>> {
    HOOK.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Takes the owned hook thread out of the static, if there is one.
///
/// The caller drops (and therefore joins) it outside the lock.
fn take_hook() -> Option<avro_hook::windows::HookThread> {
    hook_guard().take()
}

/// Reconciles the TSF profile side of the preference.
///
/// Returns whether the reconciliation succeeded.
#[must_use]
pub fn reconcile_tsf(preference: InputEnginePreference, enabled: &EnabledProfilesConfig) -> bool {
    crate::tsf_lifecycle::reconcile_for_preference(preference, enabled)
}

/// Starts or stops the hook thread so it matches `preference`.
///
/// Idempotent: a running hook is left alone when the preference needs it, and
/// no hook is spawned when it does not. Returns whether a hook is running when
/// one is needed (or, for TSF-only, whether it is now stopped).
#[must_use]
pub fn sync_hook(preference: InputEnginePreference) -> bool {
    match HookNeed::from(preference) {
        HookNeed::NotNeeded => {
            // TSF-only owns every key; a stale hook thread must be stopped.
            drop(take_hook());
            true
        }
        HookNeed::Needed => {
            let mut guard = hook_guard();
            if guard
                .as_ref()
                .is_some_and(avro_hook::windows::HookThread::is_running)
            {
                return true;
            }
            // A finished hook handle cannot be restarted; replace it below.
            *guard = None;
            *guard = avro_hook::windows::spawn();
            guard.is_some()
        }
    }
}

/// Applies the preference to both backends.
///
/// The order matters: TSF-only stops the hook before force-enabling the TSF
/// profile, and hook-only unregisters the TSF profiles (switching to the native
/// US keyboard) before starting the hook. Auto reconciles the profile from the
/// enabled-profiles set and then ensures the hook is running as the fallback.
/// Returns whether every requested step succeeded.
#[must_use]
pub fn apply(preference: InputEnginePreference, enabled: &EnabledProfilesConfig) -> bool {
    match preference {
        InputEnginePreference::TsfOnly => {
            drop(take_hook());
            reconcile_tsf(preference, enabled)
        }
        InputEnginePreference::HookOnly => {
            let tsf = reconcile_tsf(preference, enabled);
            let hook = sync_hook(preference);
            tsf && hook
        }
        InputEnginePreference::Auto => {
            let tsf = reconcile_tsf(preference, enabled);
            let hook = sync_hook(preference);
            tsf && hook
        }
    }
}

/// Stops the hook thread and waits for it to uninstall the hook.
///
/// Safe to call when no hook is running; used on host exit and by TSF-only mode.
pub fn shutdown_hook() {
    drop(take_hook());
}

/// Whether the process currently owns a running hook thread.
#[must_use]
pub fn hook_running() -> bool {
    hook_guard()
        .as_ref()
        .is_some_and(avro_hook::windows::HookThread::is_running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_need_follows_the_preference() {
        assert_eq!(
            HookNeed::for_preference(InputEnginePreference::TsfOnly),
            HookNeed::NotNeeded
        );
        assert_eq!(
            HookNeed::for_preference(InputEnginePreference::Auto),
            HookNeed::Needed
        );
        assert_eq!(
            HookNeed::for_preference(InputEnginePreference::HookOnly),
            HookNeed::Needed
        );
        for preference in [
            InputEnginePreference::Auto,
            InputEnginePreference::TsfOnly,
            InputEnginePreference::HookOnly,
        ] {
            assert_eq!(
                HookNeed::from(preference),
                HookNeed::for_preference(preference)
            );
        }
    }

    #[test]
    fn backend_predicates_agree_with_the_hook_decision() {
        for preference in [
            InputEnginePreference::Auto,
            InputEnginePreference::TsfOnly,
            InputEnginePreference::HookOnly,
        ] {
            assert_eq!(
                preference.hooks_enabled(),
                HookNeed::for_preference(preference) == HookNeed::Needed,
                "{preference:?}"
            );
        }
        assert!(InputEnginePreference::TsfOnly.tsf_enabled());
        assert!(InputEnginePreference::Auto.tsf_enabled());
        assert!(!InputEnginePreference::HookOnly.tsf_enabled());
    }

    #[test]
    fn no_hook_is_owned_before_any_preference_is_applied() {
        // The static starts empty and this test never installs a real hook.
        assert!(!hook_running());
    }
}
