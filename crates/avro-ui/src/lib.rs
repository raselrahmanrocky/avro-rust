//! Top Bar, Layout Viewer and Converter UI (plan §7) — Phase 3.
//!
//! No widget is built yet. The provisional choice is Slint for the always
//! on-top Top Bar and Tauri v2 for Settings and the Converter
//! (`docs/DECISIONS.md` R-D4); both are revisitable because no code depends on
//! them yet.
//!
//! What does exist is the data path the UI will read from: [`emoji`] answers
//! the three lookups an emoji picker makes, through `emojicon`
//! (`docs/DECISIONS.md` R-D17). Nothing here draws anything.

/// The plan phase that implements this crate.
pub const PHASE: u8 = 3;

/// Emoji lookup for the picker: emoticon, GitHub shortcode and Bengali name.
///
/// The tables come from `emojicon` (MIT) and are compiled into the binary, so
/// there is no file to load or ship beside it. Both are built once per process
/// and shared; a picker can call these on every keystroke.
pub mod emoji {
    use std::sync::OnceLock;

    use emojicon::{BengaliEmoji, Emojicon};

    /// The emoticon/shortcode table.
    fn emoticons() -> &'static Emojicon {
        static TABLE: OnceLock<Emojicon> = OnceLock::new();
        TABLE.get_or_init(Emojicon::new)
    }

    /// The Bengali-name table.
    fn bengali() -> &'static BengaliEmoji {
        static TABLE: OnceLock<BengaliEmoji> = OnceLock::new();
        TABLE.get_or_init(BengaliEmoji::new)
    }

    /// The emoji an emoticon stands for, if the emoticon is known.
    ///
    /// ```
    /// assert_eq!(avro_ui::emoji::by_emoticon("B-)"), Some("😎"));
    /// ```
    #[must_use]
    pub fn by_emoticon(emoticon: &str) -> Option<&'static str> {
        emoticons().get_by_emoticon(emoticon)
    }

    /// Every emoji a GitHub shortcode names, in the table's order.
    ///
    /// ```
    /// assert_eq!(avro_ui::emoji::by_name("cool"), ["😎", "🆒"]);
    /// ```
    #[must_use]
    pub fn by_name(name: &str) -> Vec<&'static str> {
        emoticons()
            .get_by_name(name)
            .map(Iterator::collect)
            .unwrap_or_default()
    }

    /// Every emoji a Bengali name names, in the table's order.
    ///
    /// ```
    /// assert_eq!(avro_ui::emoji::by_bengali_name("কুল"), ["🆒", "😎"]);
    /// ```
    #[must_use]
    pub fn by_bengali_name(name: &str) -> Vec<&'static str> {
        bengali()
            .get(name)
            .map(Iterator::collect)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_names_its_phase() {
        assert_eq!(PHASE, 3);
    }

    #[test]
    fn an_emoticon_finds_its_emoji() {
        assert_eq!(emoji::by_emoticon("B-)"), Some("😎"));
        // docs.rs still shows 😊 for this one; emojicon 0.5 answers 😃, and the
        // table is what the user sees.
        assert_eq!(emoji::by_emoticon(":-]"), Some("😃"));
    }

    #[test]
    fn an_unknown_emoticon_finds_nothing() {
        assert_eq!(emoji::by_emoticon("not-an-emoticon"), None);
    }

    #[test]
    fn a_github_shortcode_finds_every_emoji_it_names() {
        assert_eq!(emoji::by_name("cool"), ["😎", "🆒"]);
        assert_eq!(emoji::by_name("smile"), ["😀", "😄"]);
    }

    #[test]
    fn an_unknown_shortcode_finds_nothing() {
        assert!(emoji::by_name("no-such-shortcode").is_empty());
    }

    #[test]
    fn a_bengali_name_finds_every_emoji_it_names() {
        assert_eq!(emoji::by_bengali_name("কুল"), ["🆒", "😎"]);
        assert_eq!(emoji::by_bengali_name("লল"), ["😂", "🤣"]);
    }

    #[test]
    fn an_unknown_bengali_name_finds_nothing() {
        assert!(emoji::by_bengali_name("অজানা-নাম").is_empty());
    }
}
