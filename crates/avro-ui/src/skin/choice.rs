//! The fallback chain (`docs/SKIN_FORMAT.md` §7.5).
//!
//! The bar always draws something. Three rules, in order:
//!
//! 1. nothing chosen means the built-in default, with no notice — a fresh
//!    profile is not a failure;
//! 2. a chosen skin that loads is drawn;
//! 3. a chosen skin that does **not** load falls back to the built-in default
//!    *and* reports why. Before giving up it tries the same skin in its other
//!    format — either the other file with the chosen id, or the one entry whose
//!    *display name* matches (the picker's merged row). Drawing that fallback
//!    still produces the notice: a fallback the user did not ask for is a fact
//!    the bar has to show.
//!
//! What it deliberately never does is guess. A failing `Default.avroskin` does
//! not quietly become `Default (Classic).avroskin`, even though the two names
//! look related: the picker's job is to show what the user selected, and a bar
//! that silently swaps artwork is a bar whose user cannot tell what they are
//! looking at. The one exception is the merged row of `docs/SKIN_FORMAT.md`
//! §7.1, and it is narrow on purpose: the display name has to identify *one*
//! entry in the other format, so two skins that share a name and a format are
//! never merged into one.
//!
//! The "does it load" question is a closure rather than a dependency, because
//! this is the phase before the readers exist: [`resolve`] is the whole chain,
//! and the controller drops `VectorSkin::load` / the legacy reader into it
//! unchanged. That also keeps every edge of the chain testable with no display,
//! no files and no rasteriser.

use std::fmt;

use crate::skin::{Notice, SkinEntry, SkinError, SkinFormat, SkinId, notice};

/// What the shell's `topbar.skin_preference` setting asks for.
///
/// `Auto` is the default and what an unknown value degrades to: a settings file
/// written by a later version must not stop the bar from opening
/// (`docs/SKIN_FORMAT.md` §7.1). The setting orders the two formats; it never
/// *forbids* one. A user who set `classic` and then installed a vector-only skin
/// still gets that skin — refusing it would turn a preference into a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkinPreference {
    /// Prefer the vector file, fall back to the classic one. The default.
    #[default]
    Auto,
    /// The same order as [`Auto`](Self::Auto), said out loud.
    Vector,
    /// Prefer the classic file, fall back to the vector one.
    Classic,
}

impl SkinPreference {
    /// The preference a settings value names, with `auto` for anything else.
    ///
    /// Matching ignores ASCII case because the value is written by hand in
    /// `settings.json` as often as by this program, and refusing `Auto` would be
    /// a rule about spelling rather than about behaviour.
    #[must_use]
    pub fn parse(setting: &str) -> Self {
        if setting.eq_ignore_ascii_case("vector") {
            Self::Vector
        } else if setting.eq_ignore_ascii_case("classic") {
            Self::Classic
        } else {
            Self::Auto
        }
    }

    /// The spelling the settings file uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vector => "vector",
            Self::Classic => "classic",
        }
    }

    /// The formats to try, most wanted first.
    fn formats(self) -> [SkinFormat; 2] {
        match self {
            Self::Auto | Self::Vector => [SkinFormat::Vector, SkinFormat::LegacyV5],
            Self::Classic => [SkinFormat::LegacyV5, SkinFormat::Vector],
        }
    }
}

impl fmt::Display for SkinPreference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the bar ended up drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice<'a> {
    /// A file from disk, which the probe accepted.
    Skin {
        /// The entry to load for real.
        entry: &'a SkinEntry,
        /// Why the preferred candidate was not used, when it was not.
        ///
        /// A notice here means the bar is drawing something other than what the
        /// user chose, and says why (`docs/SKIN_FORMAT.md` §7.4).
        notice: Option<Notice>,
    },
    /// The skin compiled into the binary.
    Builtin {
        /// Why the chosen skin was not drawn; `None` when nothing was chosen.
        notice: Option<Notice>,
    },
}

/// The fallback chain: which entry to draw, or the built-in default and why not.
///
/// `probe` answers "can this entry be loaded and rendered?", which is the one
/// question this module cannot answer itself. It is called at most once per
/// candidate, in preference order, and never after one succeeds.
///
/// The chosen value is trimmed and an empty one means "nothing chosen": it comes
/// from a JSON file that is edited by hand as often as by this program, and a
/// stray newline is not a way to lose the bar's artwork.
///
/// An id is matched exactly, without case folding: it is the file stem, and two
/// files whose stems differ only by case are two files (`docs/SKIN_FORMAT.md`
/// §7.1). An id that matches nothing is not silent — the notice names it, so a
/// settings file that points at a deleted skin says so.
#[must_use]
pub fn resolve<'a, F>(
    entries: &'a [SkinEntry],
    chosen: Option<&str>,
    preference: SkinPreference,
    mut probe: F,
) -> Choice<'a>
where
    F: FnMut(&SkinEntry) -> Result<(), SkinError>,
{
    let chosen = chosen.map(str::trim).filter(|id| !id.is_empty());
    let Some(chosen) = chosen else {
        return Choice::Builtin { notice: None };
    };

    let mut candidates: Vec<&SkinEntry> = entries
        .iter()
        .filter(|entry| entry.id.as_str() == chosen)
        .collect();
    if candidates.is_empty() {
        let id = SkinId::new(chosen);
        return Choice::Builtin {
            notice: Some(notice::load_failed(
                &id,
                "no skin with that name in any skin directory",
            )),
        };
    }

    // Stable sort, so two files of the same format keep the scan order.
    let order = preference.formats();
    candidates.sort_by_key(|entry| {
        order
            .iter()
            .position(|format| *format == entry.format)
            .unwrap_or(usize::MAX)
    });

    let mut failure = None;
    let mut tried: Vec<SkinFormat> = Vec::new();
    for entry in &candidates {
        tried.push(entry.format);
        match probe(entry) {
            Ok(()) => {
                return Choice::Skin {
                    entry,
                    notice: failure,
                };
            }
            Err(error) => {
                if failure.is_none() {
                    failure = Some(notice::load_failed(&entry.id, error));
                }
            }
        }
    }

    // The picker's merged row: one skin, two files, one display name
    // (`docs/SKIN_FORMAT.md` §7.1). The persisted choice is an id, so the row
    // has to be reconstructed — and only when the name identifies exactly one
    // entry in the other format. Two entries with that name are two skins, and
    // choosing between them is not this function's decision to make.
    let name = candidates[0].display_name().to_owned();
    for format in order
        .iter()
        .copied()
        .filter(|format| !tried.contains(format))
    {
        let mut same_name = entries.iter().filter(|entry| {
            entry.format == format
                && entry.id.as_str() != chosen
                && entry.display_name() == name.as_str()
        });
        let Some(sibling) = same_name.next() else {
            continue;
        };
        if same_name.next().is_some() {
            continue;
        }
        match probe(sibling) {
            Ok(()) => {
                return Choice::Skin {
                    entry: sibling,
                    notice: failure,
                };
            }
            Err(error) => {
                if failure.is_none() {
                    failure = Some(notice::load_failed(&sibling.id, error));
                }
            }
        }
    }
    Choice::Builtin { notice: failure }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;

    fn entry(id: &str, format: SkinFormat) -> SkinEntry {
        SkinEntry {
            id: SkinId::new(id),
            path: PathBuf::from(format!("{id}.avroskin")),
            format,
            name: None,
        }
    }

    fn both() -> Vec<SkinEntry> {
        vec![
            entry("Default", SkinFormat::Vector),
            entry("Default", SkinFormat::LegacyV5),
        ]
    }

    fn named(id: &str, format: SkinFormat, name: &str) -> SkinEntry {
        SkinEntry {
            name: Some(String::from(name)),
            ..entry(id, format)
        }
    }

    /// Probes every entry, recording the order, and fails the formats named.
    fn probing<'a>(
        log: &'a RefCell<Vec<SkinFormat>>,
        fail: &'a [SkinFormat],
    ) -> impl FnMut(&SkinEntry) -> Result<(), SkinError> + 'a {
        move |entry: &SkinEntry| {
            log.borrow_mut().push(entry.format);
            if fail.contains(&entry.format) {
                Err(SkinError::BadBitmap(String::from("test failure")))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn nothing_chosen_is_the_builtin_with_no_notice() {
        let entries = both();
        for chosen in [None, Some(""), Some("   ")] {
            match resolve(&entries, chosen, SkinPreference::Auto, |_| Ok(())) {
                Choice::Builtin { notice } => assert!(notice.is_none(), "{chosen:?}"),
                other => panic!("{chosen:?} chose {other:?}"),
            }
        }
    }

    #[test]
    fn an_id_that_matches_nothing_falls_back_and_says_so() {
        let entries = both();
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Gone"),
            SkinPreference::Auto,
            probing(&log, &[]),
        );
        assert!(log.borrow().is_empty(), "nothing was there to probe");
        match choice {
            Choice::Builtin { notice } => {
                let notice = notice.expect("a missing skin is a failure");
                assert_eq!(notice.id().as_str(), "Gone");
                assert!(notice.reason().contains("no skin"), "{}", notice.reason());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_vector_file_is_preferred_and_the_classic_one_is_never_probed() {
        let entries = both();
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Auto,
            probing(&log, &[]),
        );
        assert_eq!(*log.borrow(), vec![SkinFormat::Vector]);
        match choice {
            Choice::Skin { entry, notice } => {
                assert_eq!(entry.format, SkinFormat::Vector);
                assert!(notice.is_none(), "nothing failed, so nothing to report");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_broken_vector_file_falls_back_to_the_classic_one_with_a_notice() {
        let entries = both();
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Auto,
            probing(&log, &[SkinFormat::Vector]),
        );
        assert_eq!(
            *log.borrow(),
            vec![SkinFormat::Vector, SkinFormat::LegacyV5],
            "both candidates were tried, in preference order",
        );
        match choice {
            Choice::Skin { entry, notice } => {
                assert_eq!(entry.format, SkinFormat::LegacyV5);
                let notice = notice.expect("a recovered fallback is visible");
                assert_eq!(notice.id().as_str(), "Default");
                assert!(notice.to_string().starts_with("Skin failed to load: "));
                assert!(notice.reason().contains("BMP"), "{}", notice.reason());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_classic_preference_tries_the_legacy_file_first() {
        let entries = both();
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Classic,
            probing(&log, &[]),
        );
        assert_eq!(*log.borrow(), vec![SkinFormat::LegacyV5]);
        match choice {
            Choice::Skin { entry, notice } => {
                assert_eq!(entry.format, SkinFormat::LegacyV5);
                assert!(notice.is_none());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_classic_preference_still_uses_a_vector_only_skin() {
        let entries = vec![entry("Vector Only", SkinFormat::Vector)];
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Vector Only"),
            SkinPreference::Classic,
            probing(&log, &[]),
        );
        assert_eq!(*log.borrow(), vec![SkinFormat::Vector]);
        assert!(matches!(choice, Choice::Skin { notice: None, .. }));
    }

    #[test]
    fn a_broken_classic_file_with_the_classic_preference_falls_back_to_vector() {
        let entries = both();
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Classic,
            probing(&log, &[SkinFormat::LegacyV5]),
        );
        assert_eq!(
            *log.borrow(),
            vec![SkinFormat::LegacyV5, SkinFormat::Vector],
        );
        match choice {
            Choice::Skin { entry, notice } => {
                assert_eq!(entry.format, SkinFormat::Vector);
                assert!(notice.is_some());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_broken_vector_file_does_not_borrow_a_similar_name() {
        // `Default` fails; `Default (Classic)` is a *different* id, however much
        // the names look alike. Guessing is how a picker loses trust.
        let entries = vec![
            entry("Default", SkinFormat::Vector),
            entry("Default (Classic)", SkinFormat::LegacyV5),
        ];
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Auto,
            probing(&log, &[SkinFormat::Vector]),
        );
        assert_eq!(
            *log.borrow(),
            vec![SkinFormat::Vector],
            "only the id was tried"
        );
        match choice {
            Choice::Builtin { notice } => assert!(notice.is_some()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn when_every_candidate_fails_the_builtin_comes_with_the_first_reason() {
        let entries = both();
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Auto,
            probing(&log, &[SkinFormat::Vector, SkinFormat::LegacyV5]),
        );
        assert_eq!(
            *log.borrow(),
            vec![SkinFormat::Vector, SkinFormat::LegacyV5],
        );
        match choice {
            Choice::Builtin { notice } => {
                let notice = notice.expect("two failures are still a failure");
                assert!(
                    notice
                        .to_string()
                        .starts_with("Skin failed to load: Default: "),
                    "{}",
                    notice,
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_id_is_matched_exactly() {
        let entries = vec![entry("default", SkinFormat::Vector)];
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Auto,
            probing(&log, &[]),
        );
        assert!(log.borrow().is_empty(), "case is not folded");
        assert!(matches!(choice, Choice::Builtin { notice: Some(_) }));
    }

    #[test]
    fn a_merged_row_falls_back_to_the_other_format_of_the_same_display_name() {
        // The picker shows one row for these two files (§7.1); the persisted
        // choice is the preferred file's id, so the row is rebuilt from the name.
        let entries = vec![
            named("Default", SkinFormat::Vector, "Default"),
            named("Default (Classic)", SkinFormat::LegacyV5, "Default"),
        ];
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default"),
            SkinPreference::Auto,
            probing(&log, &[SkinFormat::Vector]),
        );
        assert_eq!(
            *log.borrow(),
            vec![SkinFormat::Vector, SkinFormat::LegacyV5],
        );
        match choice {
            Choice::Skin { entry, notice } => {
                assert_eq!(entry.id.as_str(), "Default (Classic)");
                assert!(notice.is_some(), "the merged fallback is announced");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_merged_row_draws_the_file_its_persisted_id_names() {
        // The row's preferred file is the one the picker stored, so the
        // preference setting cannot re-pick it; the preference orders candidates
        // for a single id (see the tests above), it does not outvote an id.
        let entries = vec![
            named("Default", SkinFormat::Vector, "Default"),
            named("Default (Classic)", SkinFormat::LegacyV5, "Default"),
        ];
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Default (Classic)"),
            SkinPreference::Classic,
            probing(&log, &[]),
        );
        assert_eq!(*log.borrow(), vec![SkinFormat::LegacyV5]);
        match choice {
            Choice::Skin { entry, notice } => {
                assert_eq!(entry.id.as_str(), "Default (Classic)");
                assert!(notice.is_none());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_shared_name_that_fits_two_skins_is_not_merged() {
        // `Avro Vista` 1.0 and 2.0 are two skins with one display name. The
        // vector entry fails; neither classic file may be substituted, because
        // which one the user meant is a question only the picker can answer.
        let entries = vec![
            named("Avro Vista (vector)", SkinFormat::Vector, "Avro Vista"),
            named("Avro Vista", SkinFormat::LegacyV5, "Avro Vista"),
            named("Avro Vista 2", SkinFormat::LegacyV5, "Avro Vista"),
        ];
        let log = RefCell::new(Vec::new());
        let choice = resolve(
            &entries,
            Some("Avro Vista (vector)"),
            SkinPreference::Auto,
            probing(&log, &[SkinFormat::Vector]),
        );
        assert_eq!(*log.borrow(), vec![SkinFormat::Vector], "no substitution");
        assert!(matches!(choice, Choice::Builtin { notice: Some(_) }));
    }

    #[test]
    fn a_settings_value_the_build_does_not_know_means_auto() {
        assert_eq!(SkinPreference::parse("auto"), SkinPreference::Auto);
        assert_eq!(SkinPreference::parse("vector"), SkinPreference::Vector);
        assert_eq!(SkinPreference::parse("classic"), SkinPreference::Classic);
        assert_eq!(SkinPreference::parse("Classic"), SkinPreference::Classic);
        assert_eq!(SkinPreference::parse("AUTO"), SkinPreference::Auto);
        assert_eq!(SkinPreference::parse("future"), SkinPreference::Auto);
        assert_eq!(SkinPreference::parse(""), SkinPreference::Auto);
        assert_eq!(SkinPreference::default(), SkinPreference::Auto);
        for preference in [
            SkinPreference::Auto,
            SkinPreference::Vector,
            SkinPreference::Classic,
        ] {
            assert_eq!(SkinPreference::parse(preference.as_str()), preference);
        }
    }
}
