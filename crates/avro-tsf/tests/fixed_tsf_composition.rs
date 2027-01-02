//! TSF inline composition for fixed keyboard layouts.
//!
//! The COM shell cannot run without a TSF host, so these tests drive the same
//! pure decisions it uses: the shipped National (Jatiya) studio layout through
//! `avro_core::Session`, the plans from `avro_tsf::plan` and
//! `avro_tsf::fixed_tsf`, and a small stand-in for a TSF context that tracks
//! the open composition, the committed document text and the keys replayed to
//! the host.
//!
//! The settings are read from a real `settings.json` through `Store`, so the
//! inline-composition, prediction and auto-commit switches are exercised from
//! the same configuration the TSF service reads.

use std::fs;
use std::path::PathBuf;

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::load_json;
use avro_core::{OutputMode, Phase, Session, SuggestionOptions};
use avro_tsf::fixed_tsf::{self, FixedTsfOptions, SpaceAction};
use avro_tsf::key::{self, KeyboardState};
use avro_tsf::plan::{self, CompositionAction, RangePlan};
use avro_tsf::store::Store;

const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_SPACE: u32 = 0x20;
const VK_M: u32 = 0x4D;
const VK_F: u32 = 0x46;
const VK_PERIOD: u32 = 0xBE;

const STUDIO_JATIYA: &str = include_str!("../../../tests/fixtures/studio/jatiya.json");

/// The number of UTF-16 units in `text`, the unit TSF ranges and the engine
/// both count in.
fn units(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// Drops `count` UTF-16 units from the end of `text`.
fn truncate_units(text: &mut String, count: u32) {
    let keep = text.encode_utf16().count().saturating_sub(count as usize);
    let mut seen = 0usize;
    let mut cut = 0usize;
    for (index, ch) in text.char_indices() {
        let width = ch.len_utf16();
        if seen + width > keep {
            break;
        }
        seen += width;
        cut = index + ch.len_utf8();
    }
    text.truncate(cut);
}

/// A temporary settings folder for one simulated TSF context.
fn settings_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "avro-tsf-fixed-composition-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("the settings folder is created");
    dir
}

/// The fixture used as the active layout document; an absolute path keeps the
/// test independent of the machine's installed layout folder.
fn jatiya_fixture() -> PathBuf {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/studio/jatiya.json");
    path.canonicalize().unwrap_or(path)
}

/// Types `AltGr+F`, `M` with the modifiers Windows reports (`AltGr` is
/// `Ctrl+Alt`). The layout fixture maps those keys to `আ` and `ম`.
fn altgr() -> KeyboardState {
    KeyboardState {
        ctrl: true,
        alt: true,
        ..KeyboardState::default()
    }
}

fn plain() -> KeyboardState {
    KeyboardState::default()
}

/// One simulated TSF context for a fixed layout.
///
/// `composition` is what `ITfComposition` holds while active (`None` outside a
/// composition), `committed` is the text that has left the composition, and
/// `host_keys` records the keys the shell replayed to the host after ending a
/// composition.
struct FixedTsf {
    session: Session,
    options: FixedTsfOptions,
    composition: String,
    composition_units: u32,
    committed: String,
    host_keys: Vec<u32>,
    dir: PathBuf,
}

impl Drop for FixedTsf {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl FixedTsf {
    /// Opens the National layout with the three TSF options written into a real
    /// settings file and read back through [`Store`].
    fn new(name: &str, inline: bool, prediction: bool, auto_space: bool) -> Self {
        let dir = settings_dir(name);
        let settings = serde_json::json!({
            "config": {
                "config_version": 1,
                "output": { "output_mode": "unicode" },
                "fixed_layouts": {
                    "layout_id": "jatiya-modern",
                    "layout_name": "National (Jatiya)",
                    "custom_layout_path": jatiya_fixture().to_string_lossy(),
                    "tsf_inline_composition": inline,
                    "enable_word_prediction": prediction,
                    "auto_commit_on_space": auto_space
                }
            }
        });
        fs::write(
            dir.join("settings.json"),
            serde_json::to_string(&settings).expect("the settings serialize"),
        )
        .expect("the settings file is written");
        let store = Store::default();
        store.reload_with(Some(dir.clone()), Some(dir.join("learned.json")));
        let options = store.fixed_tsf_options();

        let layout = load_json(STUDIO_JATIYA.as_bytes()).expect("the National layout parses");
        let mut session = Session::new(layout).expect("the National layout opens");
        store.apply_to(&mut session);
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert_eq!(session.mode(), OutputMode::Unicode);
        Self {
            session,
            options,
            composition: String::new(),
            composition_units: 0,
            committed: String::new(),
            host_keys: Vec::new(),
            dir,
        }
    }

    fn options(&self) -> FixedTsfOptions {
        self.options
    }

    /// Whether this session uses the TSF inline composition pipeline.
    fn inline(&self) -> bool {
        self.options
            .inline_active(self.session.mode() == OutputMode::Unicode)
    }

    /// The active `ITfComposition`'s text, or `None` when no composition is
    /// open.
    fn composition(&self) -> Option<&str> {
        (self.composition_units > 0).then_some(self.composition.as_str())
    }

    fn composition_active(&self) -> bool {
        self.composition_units > 0
    }

    fn committed(&self) -> &str {
        &self.committed
    }

    fn host_keys(&self) -> &[u32] {
        &self.host_keys
    }

    /// The candidate rows the floating card would show for the current word.
    fn candidates(&self) -> Vec<String> {
        if !self.options.enable_word_prediction {
            return Vec::new();
        }
        if self.session.fixed_word().is_none_or(|word| word.is_empty()) {
            return Vec::new();
        }
        let Some(suggestion) = self.session.suggestion(&SuggestionOptions {
            limit: 40,
            ..SuggestionOptions::default()
        }) else {
            return Vec::new();
        };
        // The card only opens when there is something besides the typed word.
        if suggestion.candidates().len() <= 1 {
            return Vec::new();
        }
        suggestion.texts().map(str::to_owned).collect()
    }

    /// Erases committed text before the caret, used by the direct fixed path.
    fn erase_committed(&mut self, erase: u32) {
        truncate_units(&mut self.committed, erase);
    }

    /// Applies a range plan the way the TSF edit session does.
    fn apply(&mut self, plan: &RangePlan) {
        match plan.composition {
            CompositionAction::Start => {
                self.erase_committed(plan.erase);
                self.composition = plan.insert.clone();
                self.composition_units = units(&plan.insert);
            }
            CompositionAction::Transient => {
                self.erase_committed(plan.erase);
                self.committed.push_str(&plan.insert);
            }
            CompositionAction::Update => {
                truncate_units(&mut self.composition, plan.erase);
                self.composition.push_str(&plan.insert);
                self.composition_units = units(&self.composition);
                if self.composition_units == 0 {
                    // Ending an empty composition leaves no visible text.
                    self.composition.clear();
                }
            }
            CompositionAction::End | CompositionAction::Commit => {
                truncate_units(&mut self.composition, plan.erase);
                self.composition.push_str(&plan.insert);
                self.committed.push_str(&self.composition);
                self.composition.clear();
                self.composition_units = 0;
            }
            CompositionAction::Clear => {
                self.composition.clear();
                self.composition_units = 0;
            }
            CompositionAction::None => {
                if plan.erase > 0 || !plan.insert.is_empty() {
                    self.erase_committed(plan.erase);
                    self.committed.push_str(&plan.insert);
                }
            }
        }
    }

    /// Presses one key with `state` as the keyboard modifiers, following the
    /// decisions `OnKeyDown` makes for a fixed layout in inline mode.
    fn press(&mut self, vk: u32, state: KeyboardState) -> bool {
        let event = key::event(vk, None, state, Phase::Down);
        if !self.inline() {
            // Inline composition off (or ANSI): the fixed layout types straight
            // into the document and starts no composition.
            let edit = self.session.key(event);
            let plan = plan::plan_fixed(&edit);
            if plan.pass_to_host {
                self.host_key(vk);
                return false;
            }
            self.erase_committed(plan.erase);
            self.committed.push_str(&plan.insert);
            return true;
        }

        if self.composition_units > 0 {
            // Space finalizes the word: auto-commit writes the space itself,
            // otherwise the host's own space is replayed after the composition.
            if vk == VK_SPACE {
                match fixed_tsf::space_action(
                    self.options.auto_commit_on_space,
                    self.composition_units,
                ) {
                    SpaceAction::Commit(plan) => {
                        self.apply(&plan);
                        self.session.reset();
                    }
                    SpaceAction::EndAndPass => {
                        self.apply(&fixed_tsf::end_plan());
                        self.session.reset();
                        self.host_key(VK_SPACE);
                    }
                }
                return true;
            }
            if vk == VK_BACK {
                // Backspace erases inside the composition; the Update ends the
                // composition when the word becomes empty.
                let edit = self.session.key(event);
                let plan = fixed_tsf::word_plan(&edit, self.composition_units)
                    .expect("backspace stays inside the composition");
                self.apply(&plan);
                return true;
            }
            if vk == VK_RETURN {
                // Enter finishes the word and is replayed to the host.
                self.apply(&fixed_tsf::end_plan());
                self.session.reset();
                self.host_key(vk);
                return true;
            }

            let symbol_key = key::is_symbol_key(vk, state);
            let edit = self.session.key(event);
            let text = if edit.insert.is_empty() {
                None
            } else {
                Some(edit.insert.clone())
            };
            let punctuation = symbol_key && !text.as_deref().is_some_and(fixed_tsf::is_word_text);
            if punctuation {
                let plan = fixed_tsf::punctuation_plan(
                    text.as_deref().unwrap_or(""),
                    self.composition_units,
                );
                self.apply(&plan);
                self.session.reset();
                return true;
            }
            let plan = fixed_tsf::word_plan(&edit, self.composition_units)
                .expect("the engine stays inside the composition");
            self.apply(&plan);
            return true;
        }

        // No composition is open. Space, Enter and Backspace belong to the
        // host, and punctuation is written without opening a composition.
        if matches!(vk, VK_SPACE | VK_RETURN | VK_BACK) {
            let edit = self.session.key(event);
            if edit.is_noop() && !edit.swallow {
                self.host_key(vk);
            }
            return false;
        }
        let symbol_key = key::is_symbol_key(vk, state);
        let edit = self.session.key(event);
        let text = if edit.insert.is_empty() {
            None
        } else {
            Some(edit.insert.clone())
        };
        let punctuation = symbol_key && !text.as_deref().is_some_and(fixed_tsf::is_word_text);
        if punctuation {
            let plan = fixed_tsf::punctuation_plan(text.as_deref().unwrap_or(""), 0);
            self.apply(&plan);
            self.session.reset();
            return true;
        }
        let plan = fixed_tsf::word_plan(&edit, 0).expect("a valid start plan");
        self.apply(&plan);
        true
    }

    /// The host's own handling of a key the shell did not consume.
    fn host_key(&mut self, vk: u32) {
        self.host_keys.push(vk);
        match vk {
            VK_SPACE => self.committed.push(' '),
            VK_RETURN => self.committed.push('\n'),
            VK_BACK => self.erase_committed(1),
            _ => {}
        }
    }

    /// Selects a candidate row by its index, the way a number-row key or a
    /// click does.
    fn select_candidate(&mut self, index: usize) -> bool {
        let rows = self.candidates();
        let Some(word) = rows.get(index).cloned() else {
            return false;
        };
        if self.composition_units == 0 {
            return false;
        }
        let plan = fixed_tsf::candidate_commit_plan(self.composition_units, word);
        self.apply(&plan);
        self.session.reset();
        true
    }

    fn type_aam(&mut self) {
        assert!(
            self.press(VK_F, altgr()),
            "AltGr+F types the first character"
        );
        assert!(self.press(VK_M, plain()), "M extends the word");
    }
}

#[test]
fn test_fixed_layout_tsf_composition_lifecycle() {
    let mut tsf = FixedTsf::new("lifecycle", true, true, true);
    assert!(tsf.options().inline_composition);
    assert!(tsf.options().enable_word_prediction);
    assert!(tsf.options().auto_commit_on_space);
    assert_eq!(
        tsf.composition(),
        None,
        "no composition before the first key"
    );
    assert!(tsf.committed().is_empty());

    // First character of the word: AltGr+F types `আ` and starts a TSF
    // composition.
    assert!(tsf.press(VK_F, altgr()), "AltGr+F is the layout's key");
    assert!(
        tsf.composition_active(),
        "ITfComposition is active after the first key"
    );
    assert_eq!(tsf.composition(), Some("আ"));
    assert!(
        tsf.committed().is_empty(),
        "the first character is still in the composition"
    );
    let first = tsf.candidates();
    assert!(
        first.iter().any(|word| word == "আমার"),
        "candidates are already generated for the এক-character prefix: {first:?}"
    );

    // Second character: the same composition is updated to `আম`.
    assert!(tsf.press(VK_M, plain()));
    assert!(tsf.composition_active());
    assert_eq!(tsf.composition(), Some("আম"));
    assert!(
        tsf.committed().is_empty(),
        "the typed word has not been committed while composing"
    );
    let rows = tsf.candidates();
    for expected in ["আম", "আমার", "আমাদের"] {
        assert!(
            rows.iter().any(|word| word == expected),
            "the candidate list for আম must contain {expected:?}: {rows:?}"
        );
    }
}

#[test]
fn test_fixed_layout_tsf_candidate_commit() {
    let mut tsf = FixedTsf::new("candidate-commit", true, true, true);
    tsf.type_aam();
    assert_eq!(tsf.composition(), Some("আম"));

    // Choose `আমার` exactly as a number-row key or a click does.
    let rows = tsf.candidates();
    let index = rows
        .iter()
        .position(|word| word == "আমার")
        .expect("আমার is offered for আম");
    assert!(tsf.select_candidate(index));

    assert!(
        !tsf.composition_active(),
        "selecting a candidate ends the composition"
    );
    assert_eq!(tsf.composition(), None);
    assert_eq!(
        tsf.committed(),
        "আমার",
        "the chosen word replaces the whole composition"
    );
    assert!(
        tsf.candidates().is_empty(),
        "the candidate list is dismissed after the commit"
    );
}

#[test]
fn test_fixed_layout_tsf_composition_toggle() {
    let mut tsf = FixedTsf::new("toggle-off", false, true, true);
    assert!(
        !tsf.options().inline_composition,
        "the settings file switched inline composition off"
    );
    tsf.type_aam();
    assert!(
        !tsf.composition_active(),
        "no ITfComposition is started when inline composition is disabled"
    );
    assert_eq!(tsf.composition(), None);
    assert_eq!(
        tsf.committed(),
        "আম",
        "the characters are committed directly to the document"
    );
}

#[test]
fn test_fixed_layout_tsf_backspace_erases_inside_the_composition() {
    let mut tsf = FixedTsf::new("backspace", true, true, true);
    tsf.type_aam();
    assert_eq!(tsf.composition(), Some("আম"));

    assert!(tsf.press(VK_BACK, plain()));
    assert!(
        tsf.composition_active(),
        "the composition stays open with text left"
    );
    assert_eq!(tsf.composition(), Some("আ"));
    assert!(tsf.committed().is_empty());

    // The second Backspace empties the composition, which ends it and dismisses
    // the candidates.
    assert!(tsf.press(VK_BACK, plain()));
    assert!(!tsf.composition_active(), "an empty composition is ended");
    assert_eq!(tsf.composition(), None);
    assert!(
        tsf.committed().is_empty(),
        "no text was committed by the erases"
    );
    assert!(tsf.candidates().is_empty());
}

#[test]
fn test_fixed_layout_tsf_space_finalizes_composition() {
    let mut tsf = FixedTsf::new("space", true, true, true);
    tsf.type_aam();
    assert!(tsf.press(VK_SPACE, plain()));
    assert!(!tsf.composition_active(), "Space ends the composition");
    assert_eq!(
        tsf.committed(),
        "আম ",
        "the typed word and one space are committed"
    );
    assert!(tsf.candidates().is_empty());
    assert!(
        tsf.host_keys().is_empty(),
        "auto-commit writes the space itself and consumes the key"
    );

    // With auto-commit off, the composition still ends, but the host inserts
    // its own replayed space.
    let mut manual = FixedTsf::new("space-manual", true, true, false);
    manual.type_aam();
    assert!(manual.press(VK_SPACE, plain()));
    assert!(
        !manual.composition_active(),
        "Space still ends the composition"
    );
    assert_eq!(manual.committed(), "আম ");
    assert_eq!(
        manual.host_keys(),
        &[VK_SPACE],
        "the host's own space is replayed after the composition ends"
    );
}

#[test]
fn test_fixed_layout_tsf_punctuation_ends_composition() {
    let mut tsf = FixedTsf::new("punctuation", true, true, true);
    tsf.type_aam();
    // The National layout maps `.` to ASCII `.`, which is punctuation.
    assert!(tsf.press(VK_PERIOD, plain()));
    assert!(
        !tsf.composition_active(),
        "punctuation ends the composition"
    );
    assert_eq!(
        tsf.committed(),
        "আম.",
        "the word is finalized and the punctuation is inserted after it"
    );

    // The next word starts a fresh composition rather than continuing the old one.
    tsf.type_aam();
    assert_eq!(
        tsf.composition(),
        Some("আম"),
        "a new word opens a new composition"
    );
}

#[test]
fn test_fixed_layout_tsf_prediction_toggle() {
    let mut tsf = FixedTsf::new("no-prediction", true, false, true);
    assert!(!tsf.options().enable_word_prediction);
    tsf.type_aam();
    assert!(
        tsf.composition_active(),
        "inline composition is independent of candidate prediction"
    );
    assert_eq!(tsf.composition(), Some("আম"));
    assert!(
        tsf.candidates().is_empty(),
        "no candidate suggestions are generated while prediction is off"
    );
}

#[test]
fn test_fixed_layout_tsf_reph_and_prekar_conjunct() {
    // The National layout's keys for `ব`, `া`, `ি`, `ষ`, `Reph`, `ক`:
    // the reph moves in front of `ষ` even though the kar is already attached.
    let shift = KeyboardState {
        shift: true,
        ..KeyboardState::default()
    };
    let mut tsf = FixedTsf::new("tsf-reph-prekar", true, true, true);
    for (vk, state) in [
        (b'H' as u32, plain()),
        (b'F' as u32, plain()),
        (b'D' as u32, plain()),
        (b'N' as u32, shift),
        (b'A' as u32, shift),
        (b'J' as u32, plain()),
    ] {
        assert!(tsf.press(vk, state));
    }
    assert_eq!(
        tsf.composition(),
        Some("বার্ষিক"),
        "TSF composition carries the reph before the kar-bearing syllable"
    );

    // `ি` + `ষ` + `্` + `ক`: the pre-base kar waits behind the whole conjunct.
    let mut tsf = FixedTsf::new("tsf-prekar-conjunct", true, true, true);
    for (vk, state) in [
        (b'D' as u32, plain()),
        (b'N' as u32, shift),
        (b'G' as u32, plain()),
        (b'J' as u32, plain()),
    ] {
        assert!(tsf.press(vk, state));
    }
    assert_eq!(
        tsf.composition(),
        Some("ষ্কি"),
        "TSF composition keeps the conjunct intact and appends the kar after it"
    );
}
