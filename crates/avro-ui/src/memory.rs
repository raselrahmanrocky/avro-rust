//! Working-set trimming for the idle keyboard host.
//!
//! Trimming is intentionally best-effort: Windows may immediately page a
//! hot path back in, and a failure only means the pages stay resident. It is
//! never part of the input path.

/// Asks Windows to page out as much of this process's working set as it can.
///
/// Call after a heavy dialog has been dropped, when the host has settled into
/// idle, or when the bar is hidden in the tray. `EmptyWorkingSet` is the
/// documented equivalent of `SetProcessWorkingSetSize(-1, -1)`; the pages stay
/// in standby memory and fault back in quickly on the next interaction.
pub fn trim_process_memory() {
    imp::trim();
}

#[cfg(all(windows, feature = "settings-file"))]
mod imp {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    pub(super) fn trim() {
        // SAFETY: `GetCurrentProcess` returns the process pseudo-handle, which
        // is always valid for `EmptyWorkingSet` and must not be closed.
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }
}

#[cfg(not(all(windows, feature = "settings-file")))]
mod imp {
    pub(super) fn trim() {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn trimming_is_safe_to_call_at_any_time() {
        super::trim_process_memory();
    }
}
