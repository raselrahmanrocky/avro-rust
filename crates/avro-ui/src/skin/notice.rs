//! The one-line failure notice (`docs/SKIN_FORMAT.md` §7.4).
//!
//! There is no logging facility in this crate, and v1 deliberately does not add
//! one: a notice is one sentence, the demo binary already prints to stderr, and
//! the bar shows the same sentence as a disabled menu row. So [`Notice`] is a
//! value rather than a callback — the controller decides whether the line goes
//! to `eprintln!`, to the menu, or to both, and a test can compare it.
//!
//! The sentence always starts with the same five words, because it is the one
//! string a user is expected to search for when a skin does not appear.

use std::fmt;

use crate::skin::SkinId;

/// Why the bar is not drawing the skin the user chose.
///
/// The id is kept so a picker can put the notice on the row it belongs to
/// instead of in a corner of the window; the reason is the [`SkinError`]'s own
/// message, unchanged, because a second vocabulary for the same failure would
/// only give the reader two sentences to reconcile.
///
/// [`SkinError`]: crate::skin::SkinError
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    id: SkinId,
    reason: String,
}

/// A notice for a skin that did not load.
///
/// `id` is the skin that was asked for — not, in the fallback case, the one that
/// was drawn instead: the sentence is about the choice that failed.
#[must_use]
pub fn load_failed(id: &SkinId, reason: impl fmt::Display) -> Notice {
    Notice {
        id: id.clone(),
        reason: reason.to_string(),
    }
}

impl Notice {
    /// The skin that could not be drawn.
    #[must_use]
    pub fn id(&self) -> &SkinId {
        &self.id
    }

    /// The reason, as a user reads it.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Skin failed to load: {}: {}", self.id, self.reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::SkinError;

    #[test]
    fn the_sentence_says_which_skin_and_why() {
        let id = SkinId::new("Default");
        let notice = load_failed(&id, SkinError::NotASkin);
        assert_eq!(
            notice.to_string(),
            "Skin failed to load: Default: not an Avro skin: neither an SVG skin nor a legacy \
             `<Layout>` document",
        );
        assert_eq!(notice.id().as_str(), "Default");
        assert!(notice.reason().starts_with("not an Avro skin"));
    }

    #[test]
    fn a_reason_can_be_a_plain_sentence() {
        let notice = load_failed(&SkinId::new("Gone"), "no skin with that name");
        assert_eq!(
            notice.to_string(),
            "Skin failed to load: Gone: no skin with that name",
        );
    }
}
