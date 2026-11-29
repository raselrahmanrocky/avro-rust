//! What the engine hands back to a shell.

/// The replacement a shell must apply for one key event.
///
/// Two rules from plan §3.4 decide this shape:
///
/// 1. [`erase`](Self::erase) is measured in **UTF-16 code units**, because that
///    is what TSF ranges and Win32 `WM_CHAR` text use. The ANSI path may report
///    a different count than the Unicode path; the shell never recomputes it.
/// 2. The core never says "press backspace N times and type this". It says
///    "replace these N units with this string", and the shell decides *how*
///    (a TSF range, IBus `delete_surrounding_text`, IMK `setMarkedText`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Edit {
    /// UTF-16 code units to erase before the caret. `0` means pure append.
    pub erase: u32,
    /// Replacement text, in logical (Unicode) order.
    pub insert: String,
    /// Whether the composition ends here: space, enter, punctuation, focus loss.
    pub commit: bool,
    /// Whether the shell should keep a composition open and show `insert` as a
    /// preedit (TSF).
    pub composing: bool,
    /// Whether the shell must **not** pass the key on to the host.
    ///
    /// This is not the same as "the edit is empty": old style swallows a
    /// backspace that only cancels a buffered kar (nothing changes on screen,
    /// but the host must not delete a character), and it flushes a buffered kar
    /// in front of a delimiter while the delimiter itself still belongs to the
    /// host ([`passing`](Self::passing)). Defaults to `true` for
    /// [`append`](Self::append) and [`replace`](Self::replace), and `false` for
    /// [`noop`](Self::noop), which is how "the host types this key" is said.
    pub swallow: bool,
}

impl Edit {
    /// An edit that changes nothing; the shell lets the host handle the key.
    #[must_use]
    pub fn noop() -> Self {
        Self::default()
    }

    /// An edit that changes nothing **and consumes the key**: a backspace that
    /// only cancels a buffered kar, a kar key that is held in memory.
    #[must_use]
    pub fn swallow() -> Self {
        Self {
            swallow: true,
            composing: true,
            ..Self::default()
        }
    }

    /// Applies this edit and still lets the host handle the key: a buffered kar
    /// is typed in front of a delimiter that the host inserts itself.
    #[must_use]
    pub fn passing(mut self) -> Self {
        self.swallow = false;
        self
    }

    /// Appends `text` without erasing anything, keeping the composition open.
    #[must_use]
    pub fn append(text: impl Into<String>) -> Self {
        Self {
            erase: 0,
            insert: text.into(),
            commit: false,
            composing: true,
            swallow: true,
        }
    }

    /// Replaces `erase` UTF-16 code units before the caret with `text`.
    #[must_use]
    pub fn replace(erase: u32, text: impl Into<String>) -> Self {
        Self {
            erase,
            insert: text.into(),
            commit: false,
            composing: true,
            swallow: true,
        }
    }

    /// Whether this edit leaves the document untouched.
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.erase == 0 && self.insert.is_empty()
    }

    /// Ends the composition with this edit.
    #[must_use]
    pub fn committing(mut self) -> Self {
        self.commit = true;
        self.composing = false;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_noop_edit_is_the_default() {
        assert_eq!(Edit::noop(), Edit::default());
        assert!(Edit::noop().is_noop());
    }

    #[test]
    fn append_keeps_the_composition_open() {
        let edit = Edit::append("ক");
        assert_eq!(edit.erase, 0);
        assert_eq!(edit.insert, "ক");
        assert!(edit.composing);
        assert!(!edit.commit);
        assert!(!edit.is_noop());
    }

    #[test]
    fn replace_pins_the_erase_count_in_utf16_units() {
        let edit = Edit::replace(2, "ক");
        assert_eq!(edit.erase, 2);
        assert_eq!(edit.insert, "ক");
    }

    #[test]
    fn committing_ends_the_composition() {
        let edit = Edit::append("কো").committing();
        assert!(edit.commit);
        assert!(!edit.composing);
    }
}
