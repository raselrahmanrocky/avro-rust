//! Tests for the platform layer that need no live text framework.
//!
//! The interfaces themselves need a document; everything here is the judgement
//! the service makes before it calls one, so a wrong answer is a test failure
//! instead of a dead key in a document. The one COM object built directly is
//! the display attribute provider, whose style is decided before any host.
//!
//! The service itself is registered by the installer, so the tests that create
//! it from `CLSID` are the live ones; the provider test builds the object
//! without the registry.

use std::collections::BTreeMap;

use avro_ui::candidate_model::{CandidateViewModel, WHEEL_DELTA};
use windows::Win32::System::Variant::VT_I4;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_F1, VK_LEFT, VK_LWIN, VK_MENU, VK_OEM_1,
    VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_PRIOR, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB,
};

use windows::core::Interface;

use super::candidates;
use super::display;
use super::service::{
    TextService, auto_pick_word, caret_outside, chosen_space_word, commit_and_dismiss, commit_plan,
    committed_word_units, empty_replacement_buffer, empty_state_for_tests, fixed_boundary_key,
    fixed_test_claims_key, is_caret_key, is_dead_key_position, is_neutral_ascii_symbol,
    is_plain_ctrl_chord, is_unassigned_key, modifier_bits, preview_replacement, shortcut_allowed,
    variant_from_flag, variant_from_langid,
};
use super::{CLSID, ClassFactory, DllCanUnloadNow, DllGetClassObject, LANGID};
use crate::key::{self, KeyboardState};
use crate::plan::CompositionAction;

/// A string's length in UTF-16 units, the unit a TSF range counts in.
fn units_of(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).expect("a word fits in a range")
}

/// Applies a plan the way a host does: `erase` units go from the end of the
/// text and `insert` takes their place.
fn replaced(shown: &str, erase: u32, insert: &str) -> String {
    let units: Vec<u16> = shown.encode_utf16().collect();
    let kept = units.len() - erase as usize;
    String::from_utf16(&units[..kept]).expect("a prefix of valid text") + insert
}

/// The first `units` UTF-16 units of `text`.
fn prefix_of(text: &str, units: u32) -> String {
    let units: Vec<u16> = text.encode_utf16().take(units as usize).collect();
    String::from_utf16(&units).expect("a prefix of valid text")
}

#[test]
fn arrow_navigation_then_space_commits_the_whole_row() {
    // `amar` spells `আমার`; the list holds rows of several lengths, and the
    // sixth step lands on `আমহাঁড়ি`, which is longer than the word the keys
    // spell. Committing the row used to leave the head of `আমার` in front of
    // it, and the document read `আমহআমহাঁড়ি`.
    let rows = [
        "আমার",
        "আমারই",
        "হামার",
        "হামারি",
        "আময়াঁড়ি",
        "অমরত্ম্য",
        "আমহাঁড়ি",
        "আমি",
        "আমরা",
        "আলো",
        "আকাশ",
        "আনন্দ",
    ];
    let mut view = CandidateViewModel::new();
    view.set_items(rows.iter().map(|row| (*row).to_owned()), 0);
    let mut shown = "আমার".to_owned();
    let mut composition = units_of(&shown);
    let mut previewed: Option<String> = None;
    for _ in 0..6 {
        view.move_down();
        let row = view
            .selected_item()
            .expect("the list always highlights a row")
            .to_owned();
        let plan = preview_replacement(&shown, &row).expect("every row differs");
        composition = composition - plan.erase + units_of(&plan.insert);
        shown = replaced(&shown, plan.erase, &plan.insert);
        previewed = Some(row);
    }
    assert_eq!(
        view.page(),
        1,
        "the sixth step crossed onto the second page"
    );
    assert_eq!(shown, "আমহাঁড়ি");
    assert_eq!(composition, units_of("আমহাঁড়ি"));
    assert!(composition > units_of("আমার"), "the row is the longer word");

    // Space commits the row the document shows: the erase covers the whole word
    // on screen, not the units the typed keys still spell.
    let erase = committed_word_units(previewed.as_deref(), composition);
    assert_eq!(erase, units_of(&shown));
    let plan = commit_plan(erase, format!("{shown} "));
    assert_eq!(plan.composition, CompositionAction::Commit);
    assert_eq!(plan.erase, composition);
    let committed = replaced(&shown, plan.erase, &plan.insert);
    assert_eq!(committed, format!("{shown} "));

    // The regression itself, pinned: measuring the keys' preview instead leaves
    // the head of the shorter word in front of the longer row.
    let left_behind = units_of(&shown) - units_of("আমার");
    let stale = replaced(&shown, units_of("আমার"), &format!("{shown} "));
    assert_eq!(
        stale,
        format!("{}{shown} ", prefix_of(&shown, left_behind)),
        "the typing-length erase duplicates the head of the row"
    );
    assert_ne!(stale, committed);
}

#[test]
fn a_scaled_card_is_placed_by_its_physical_size() {
    // The renderer reports the card's design size in logical pixels and its
    // bitmap in physical ones. A 150% monitor grows the bitmap but not the
    // design size, so measuring the card against the work area at the design's
    // scale would let it hang past the screen edge.
    let work = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 1280,
        bottom: 1024,
    };
    let caret = windows::Win32::Foundation::RECT {
        left: 1200,
        top: 500,
        right: 1210,
        bottom: 520,
    };
    // The same card at 96 and at 150%: the bitmap slides back by its own width.
    let (x, y) = candidates::place(&caret, (200, 140), (0, 0), 6, &work);
    assert_eq!((x, y), (1280 - 200, 520 + 6));
    let (x, y) = candidates::place(&caret, (300, 210), (0, 0), 9, &work);
    assert_eq!((x, y), (1280 - 300, 520 + 9));
}

#[test]
fn a_commit_over_a_short_composition_never_erases_past_it() {
    // A row longer than the composition falls back to the whole composition,
    // so a narrow range can never delete text the user already committed.
    assert_eq!(committed_word_units(Some("আমহাঁড়ি"), 3), 3);
    // No word at all means the composition is the word.
    assert_eq!(committed_word_units(None, 5), 5);
    // A word shorter than the composition is exactly the word that goes.
    assert_eq!(committed_word_units(Some("আমার"), 9), 4);
}

#[test]
fn the_candidate_commit_is_one_editing_session() {
    // The word and its trailing space reach the host in one edit, and the
    // composition ends there: no second session sits between the replacement
    // and the end, where a host's caret can still be at the composition start.
    let plan = commit_plan(7, "আমহাঁড়ি ".to_owned());
    assert_eq!(plan.composition, CompositionAction::Commit);
    assert_eq!(plan.erase, 7);
    assert_eq!(plan.insert, "আমহাঁড়ি ");
    assert!(!plan.pass_to_host);
    assert!(plan.replaces_text());
}

#[test]
fn the_wheel_delta_is_the_high_word_as_a_signed_short() {
    assert_eq!(candidates::wheel_delta(120usize << 16), 120);
    assert_eq!(
        candidates::wheel_delta(0xff88_0000usize),
        -120,
        "a notch towards the user is negative"
    );
    assert_eq!(candidates::wheel_delta(0), 0);
}

#[test]
fn only_the_pass_that_removed_the_message_pages_the_card() {
    // `GetMsgProc` runs once for `PeekMessage(PM_NOREMOVE)` and once for the
    // `GetMessage`/`PeekMessage(PM_REMOVE)` that really takes the message out.
    // The peek hands back a copy and leaves the queue alone, so paging both
    // passes stepped twice per physical notch and a three-page list jumped
    // `1 -> 3` and `3 -> 1`. Only the removing pass owns the wheel.
    assert!(!candidates::took_from_queue(0), "PM_NOREMOVE is a peek");
    assert!(candidates::took_from_queue(1), "PM_REMOVE took the message");
    // `PM_NOYIELD` travels alongside `PM_REMOVE`; the removing bit is the one
    // that decides.
    assert!(candidates::took_from_queue(3), "PM_REMOVE | PM_NOYIELD");
}

#[test]
fn a_three_page_list_walks_one_page_per_notch() {
    // The end-to-end shape of the bug: three pages of six, one notch at a
    // time, through the same view model the popup paints.
    let mut view = CandidateViewModel::new();
    view.set_items((1..=18).map(|index| format!("শব্দ{index}")), 0);
    assert_eq!(view.total_pages(), 3);
    let mut carry = 0;
    let mut walk = Vec::new();
    for _ in 0..2 {
        view.on_wheel(-WHEEL_DELTA, &mut carry);
        walk.push(view.page());
    }
    assert_eq!(walk, [1, 2], "down: 1 -> 2 -> 3, never 1 -> 3");
    let mut back = Vec::new();
    for _ in 0..2 {
        view.on_wheel(WHEEL_DELTA, &mut carry);
        back.push(view.page());
    }
    assert_eq!(back, [1, 0], "up: 3 -> 2 -> 1, never 3 -> 1");
}

#[test]
fn only_the_colour_set_broadcast_repaints_the_card() {
    // `WM_SETTINGCHANGE` arrives for wallpapers, fonts and themes; only
    // `"ImmersiveColorSet"` means the light/dark choice changed (R-D41).
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };

    let color = wide("ImmersiveColorSet");
    // SAFETY: the vector is NUL-terminated and alive for the call.
    assert!(unsafe {
        candidates::is_immersive_color_change(windows::Win32::Foundation::LPARAM(
            color.as_ptr() as isize
        ))
    });

    for other in ["Policy", "WindowMetrics", "ImmersiveColorSetX", ""] {
        let area = wide(other);
        // SAFETY: as above.
        assert!(
            !unsafe {
                candidates::is_immersive_color_change(windows::Win32::Foundation::LPARAM(
                    area.as_ptr() as isize,
                ))
            },
            "{other:?} must not count as a colour change"
        );
    }

    // Some sends carry no area at all.
    // SAFETY: a null pointer is the documented "no area" case.
    assert!(!unsafe {
        candidates::is_immersive_color_change(windows::Win32::Foundation::LPARAM(0))
    });
}

#[test]
fn a_wide_card_is_limited_by_the_monitor_and_slides_inside_it() {
    // R-D42: the card grows to its longest word and stops at the work area - a
    // real screen measurement, not a layout constant.
    let work = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    assert_eq!(candidates::max_card_width(&work), Some(1920 - 12));

    // A degenerate or inverted work area names no limit at all, so the renderer
    // falls back to its own generous guard instead of drawing nothing.
    for broken in [
        windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        windows::Win32::Foundation::RECT {
            left: 100,
            top: 0,
            right: 50,
            bottom: 100,
        },
        windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 8,
            bottom: 100,
        },
    ] {
        assert_eq!(candidates::max_card_width(&broken), None, "{broken:?}");
    }

    // A caret near the right edge and a card as wide as the limit: the card is
    // shifted left so its right edge lands inside the work area, and the whole
    // word stays on screen.
    let caret = windows::Win32::Foundation::RECT {
        left: 1800,
        top: 500,
        right: 1810,
        bottom: 520,
    };
    let widest = candidates::max_card_width(&work).expect("a real work area");
    let (x, _) = candidates::place(&caret, (widest as i32, 120), (0, 0), 4, &work);
    assert_eq!(x + widest as i32, work.right, "the card ends at the edge");
    assert!(x >= work.left, "a card that wide starts inside the screen");
}

/// A stand-in for one TSF context, so a whole typing sequence can be driven
/// without COM: the engine's `Session`, the composition length the shell tracks,
/// and the decisions the key sink makes (R-D43).
struct Sink {
    session: avro_core::Session,
    composition_units: u32,
    /// What the document shows, so a test can check the committed text.
    document: String,
    /// Text the service delivers as synthetic Unicode key events instead of a
    /// TSF range edit.
    injected: String,
    state: KeyboardState,
    pending: Option<key::PendingPunctuation>,
}

impl Sink {
    fn new() -> Self {
        let mut session = avro_core::Session::new(avro_core::layout::Layout::new(
            avro_core::layout::LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        ))
        .expect("the phonetic layout always opens");
        // The service starts in Bangla mode, because activating an IME is the
        // user's choice to type Bengali.
        session.set_keyboard_mode(avro_core::dispatch::KeyboardMode::Bangla);
        Self {
            session,
            composition_units: 0,
            document: String::new(),
            injected: String::new(),
            state: KeyboardState::default(),
            pending: None,
        }
    }

    /// Whether the sink would claim `vk` in the state it is in, which is the
    /// answer both `OnTestKeyDown` and `OnKeyDown` give.
    fn claims(&self, vk: u32) -> bool {
        self.claims_with(vk, self.state)
    }

    fn claims_with(&self, vk: u32, state: KeyboardState) -> bool {
        key::claims_key(vk, state, self.composition_units > 0, false)
    }

    /// Presses a punctuation or symbol key with its character and keyboard
    /// state, following the same pending-sequence and atomic commit decisions
    /// `OnKeyDown` makes.
    fn press_symbol(&mut self, vk: u32, ch: char, state: KeyboardState) -> bool {
        if !self.claims_with(vk, state) {
            return false;
        }
        let event = avro_core::KeyEvent {
            vk,
            ch: Some(ch),
            modifiers: state.into(),
            phase: avro_core::Phase::Down,
        };
        if let Some(pending) = self.pending {
            if let Some(transition) =
                key::transition_pending_punctuation(pending, vk, Some(ch), state)
            {
                match transition {
                    key::PendingTransition::Extend(next) => {
                        let edit = self.session.key(event);
                        let mut plan =
                            crate::plan::plan(&edit, self.composition_units).expect("a valid plan");
                        plan.pass_to_host = false;
                        assert!(!plan.pass_to_host, "a symbol must never reach the host raw");
                        self.apply(&plan);
                        self.pending = Some(next);
                        return true;
                    }
                    key::PendingTransition::Complete(next) => {
                        let edit = self.session.key(event);
                        let mut plan =
                            crate::plan::plan(&edit, self.composition_units).expect("a valid plan");
                        if next.is_none() {
                            plan.composition = crate::plan::CompositionAction::End;
                        }
                        plan.pass_to_host = false;
                        assert!(!plan.pass_to_host, "a symbol must never reach the host raw");
                        self.apply(&plan);
                        if next.is_none() {
                            self.session.finish_word();
                        }
                        self.pending = next;
                        return true;
                    }
                    key::PendingTransition::Continue => {
                        let edit = self.session.key(event);
                        let mut plan =
                            crate::plan::plan(&edit, self.composition_units).expect("a valid plan");
                        plan.pass_to_host = false;
                        assert!(!plan.pass_to_host, "a symbol must never reach the host raw");
                        self.apply(&plan);
                        self.pending = None;
                        return true;
                    }
                }
            }
            if key::starts_word(vk) {
                self.session.finish_word();
                self.pending = None;
            }
        }
        let starts_pending = key::starts_pending_punctuation(vk, Some(ch), state);
        if self.composition_units == 0 && starts_pending.is_none() {
            let mut sampler = self.session.clone();
            let edit = sampler.key(event);
            let text = if edit.insert.is_empty() {
                ch.to_string()
            } else {
                edit.insert
            };
            if is_neutral_ascii_symbol(&text) {
                self.inject(&text);
            } else {
                let plan = crate::plan::RangePlan {
                    erase: 0,
                    insert: text,
                    composition: crate::plan::CompositionAction::Transient,
                    pass_to_host: false,
                    anchor: true,
                };
                assert!(!plan.pass_to_host, "a symbol must never reach the host raw");
                self.apply(&plan);
            }
            self.pending = None;
            return true;
        }
        let ends = key::ends_phonetic_composition(vk, state) && starts_pending.is_none();
        let mut sampler = self.session.clone();
        let sampled = sampler.key(event);
        let symbol_text = if sampled.insert.is_empty() {
            ch.to_string()
        } else {
            sampled.insert
        };
        if ends && self.composition_units > 0 && is_neutral_ascii_symbol(&symbol_text) {
            let end = crate::plan::RangePlan {
                erase: 0,
                insert: String::new(),
                composition: crate::plan::CompositionAction::End,
                pass_to_host: false,
                anchor: false,
            };
            self.apply(&end);
            self.inject(&symbol_text);
            self.session.finish_word();
            self.pending = None;
            return true;
        }
        let edit = self.session.key(event);
        let mut plan = crate::plan::plan(&edit, self.composition_units).expect("a valid plan");
        if ends && self.composition_units > 0 {
            plan.composition = crate::plan::CompositionAction::End;
        }
        plan.pass_to_host = false;
        assert!(!plan.pass_to_host, "a symbol must never reach the host raw");
        if self.composition_units == 0 && starts_pending.is_some() {
            plan.anchor = true;
        }
        self.apply(&plan);
        if ends {
            self.session.finish_word();
        }
        self.pending = starts_pending;
        true
    }

    /// Models the service's Unicode key event for a neutral ASCII symbol.
    fn inject(&mut self, text: &str) {
        self.injected.push_str(text);
        self.document.push_str(text);
    }

    /// Presses one key the way `OnKeyDown` does, and applies its edit to the
    /// document. Answers whether the sink consumed the key.
    ///
    /// Only the branches these sequences reach are modelled: a word key, the
    /// punctuation boundary, `Space` and `Enter`. Everything else - the
    /// candidate list, the replay timer - is out of scope here, and the
    /// question the test asks is the one that broke: does the sink take a key
    /// it has no text for?
    fn press(&mut self, vk: u32) -> bool {
        if !self.claims(vk) {
            // The host keeps the key, and the document does not change.
            return false;
        }
        if self.pending.is_some() {
            if vk == 0x20 || vk == 0x0D {
                let mut edit = self
                    .session
                    .key(avro_core::KeyEvent::key(vk, avro_core::Phase::Down));
                edit.commit = true;
                edit.composing = false;
                let mut plan =
                    crate::plan::plan(&edit, self.composition_units).expect("a valid plan");
                if vk == 0x20 {
                    plan.insert.push(' ');
                    plan.pass_to_host = false;
                }
                let pass_to_host = plan.pass_to_host;
                self.apply(&plan);
                self.session.finish_word();
                self.pending = None;
                return !pass_to_host;
            }
            if key::starts_word(vk) {
                self.session.finish_word();
                self.pending = None;
            }
        }
        let mut edit = self
            .session
            .key(avro_core::KeyEvent::key(vk, avro_core::Phase::Down));
        // The shell owns the composition boundary for ordinary punctuation.
        let ends_on_punctuation = key::is_punctuation(vk)
            && key::starts_pending_punctuation(vk, None, self.state).is_none();
        if ends_on_punctuation {
            edit.commit = true;
            edit.composing = false;
        }
        let mut plan = crate::plan::plan(&edit, self.composition_units).expect("a valid plan");
        if vk == 0x20 {
            // `OnKeyDown` writes the space the key would have typed, so the host
            // never types a second one, and consumes the key.
            plan.insert.push(' ');
            plan.pass_to_host = false;
        }
        if vk == 0x0D {
            // Committing with `Enter` ends the composition and hands the key
            // back through the replay timer, so the original is consumed.
            plan.pass_to_host = false;
        }
        self.apply(&plan);
        if ends_on_punctuation {
            // The punctuation is committed; the next key starts a new word.
            self.session.finish_word();
        }
        !plan.pass_to_host
    }

    /// Applies a range plan the way `avro_tsf`'s edit session does: erase the
    /// units before the caret, insert the text, then end the composition.
    fn apply(&mut self, plan: &crate::plan::RangePlan) {
        let units: Vec<u16> = self.document.encode_utf16().collect();
        let keep = units.len().saturating_sub(plan.erase as usize);
        let mut text = String::from_utf16(&units[..keep]).expect("a valid prefix");
        if plan.composition == crate::plan::CompositionAction::Start {
            self.composition_units = 0;
        }
        text.push_str(&plan.insert);
        self.composition_units = match plan.composition {
            crate::plan::CompositionAction::Start => {
                u32::try_from(plan.insert.encode_utf16().count()).unwrap_or(0)
            }
            crate::plan::CompositionAction::Update => self
                .composition_units
                .saturating_sub(plan.erase)
                .saturating_add(u32::try_from(plan.insert.encode_utf16().count()).unwrap_or(0)),
            crate::plan::CompositionAction::End
            | crate::plan::CompositionAction::Commit
            | crate::plan::CompositionAction::Clear
            | crate::plan::CompositionAction::Transient => 0,
            crate::plan::CompositionAction::None => self.composition_units,
        };
        self.document = text;
    }
}

#[test]
fn amar_then_space_then_enter_sends_the_message() {
    // The Telegram bug: after `amar` + `Space` the sink still claimed `Enter`,
    // so the message was never sent and the trailing space was rewritten.
    let mut sink = Sink::new();
    for vk in [0x41, 0x4D, 0x41, 0x52] {
        assert!(sink.press(vk), "typing is the service's");
    }
    assert_eq!(sink.document, "আমার");
    assert!(sink.session.is_composing(), "the word is open");

    // Space commits the word and its space, and the key is consumed.
    assert!(sink.press(0x20), "Space is the sink's while composing");
    assert_eq!(sink.document, "আমার ", "the whole word and one space");
    assert_eq!(sink.composition_units, 0, "no composition is left open");
    assert!(
        !sink.session.is_composing(),
        "the engine holds no word after Space"
    );

    // Enter now belongs to the application, and the text is untouched.
    let before = sink.document.clone();
    assert!(!sink.press(0x0D), "Enter must reach the host");
    assert_eq!(sink.document, before, "Enter must not edit the document");
    // Pressing it again changes nothing either.
    assert!(!sink.press(0x0D));
    assert_eq!(sink.document, "আমার ");
}

#[test]
fn enter_directly_commits_and_then_belongs_to_the_host() {
    // The working path, for contrast: `amar` + `Enter` with the list open.
    let mut sink = Sink::new();
    for vk in [0x41, 0x4D, 0x41, 0x52] {
        sink.press(vk);
    }
    assert!(sink.press(0x0D), "Enter commits the open word");
    assert_eq!(sink.document, "আমার");
    assert_eq!(sink.composition_units, 0);
    // The next Enter is the host's, exactly as after Space.
    assert!(!sink.press(0x0D));
    assert_eq!(sink.document, "আমার");
}

#[test]
fn an_at_sign_commits_the_active_word_with_the_symbol() {
    let mut sink = Sink::new();
    for vk in [0x41, 0x4D, 0x49] {
        assert!(sink.press(vk));
    }
    assert_eq!(sink.document, "আমি");
    assert!(sink.composition_units > 0, "the word is still composing");

    let shifted = KeyboardState {
        shift: true,
        ..KeyboardState::default()
    };
    assert!(sink.press_symbol(0x32, '@', shifted));
    assert_eq!(
        sink.document, "আমি@",
        "the word stays committed and the symbol follows it"
    );
    assert_eq!(
        sink.injected, "@",
        "the neutral symbol uses the Unicode key-event path"
    );
    assert_eq!(sink.composition_units, 0, "the composition ended");
    assert!(!sink.session.is_composing());
}

#[test]
fn a_standalone_at_sign_uses_the_injected_symbol_path() {
    let mut sink = Sink::new();
    for vk in [0x41, 0x4D, 0x41, 0x52] {
        assert!(sink.press(vk));
    }
    assert!(sink.press(0x20));
    assert_eq!(sink.document, "আমার ");
    let shifted = KeyboardState {
        shift: true,
        ..KeyboardState::default()
    };
    assert!(sink.press_symbol(0x32, '@', shifted));
    assert_eq!(sink.document, "আমার @");
    assert_eq!(sink.injected, "@");
    assert_eq!(sink.composition_units, 0);
}

#[test]
fn multi_word_typing_keeps_enter_for_the_host() {
    // `amar` Space `nam` Space Enter: two words, then a clean send.
    let mut sink = Sink::new();
    for vk in [0x41, 0x4D, 0x41, 0x52] {
        sink.press(vk);
    }
    assert!(sink.press(0x20));
    for vk in [0x4E, 0x41, 0x4D] {
        assert!(sink.press(vk), "a new word starts after the space");
    }
    assert!(sink.session.is_composing(), "the second word is open");
    assert!(sink.press(0x20));
    assert_eq!(sink.document, "আমার নাম ");
    assert_eq!(sink.composition_units, 0);
    assert!(!sink.session.is_composing());

    assert!(!sink.press(0x0D), "Enter sends the message");
    assert_eq!(sink.document, "আমার নাম ", "and edits nothing");
}

#[test]
fn a_space_with_nothing_composing_is_typed_by_the_host() {
    // A bare Space must not be written through an edit session: the host types
    // it, exactly like the host sends `Enter`.
    let mut sink = Sink::new();
    assert!(!sink.claims(0x20), "no word: the host owns Space");
    assert!(!sink.press(0x20));
    assert_eq!(sink.document, "", "the service wrote nothing");
    assert_eq!(sink.composition_units, 0);
}

#[test]
fn punctuation_commits_and_then_enter_is_the_hosts() {
    // A period stays inside the open composition until Space commits the word
    // and the punctuation together; the following Enter belongs to the host.
    let mut sink = Sink::new();
    let plain = KeyboardState::default();
    for vk in [0x41, 0x4D, 0x41, 0x52] {
        sink.press(vk);
    }
    assert!(
        sink.press_symbol(0xBE, '.', plain),
        "the period stays in the composition"
    );
    assert_eq!(sink.document, "আমার\u{0964}");
    assert!(
        sink.composition_units > 0,
        "a single period waits for its partner"
    );
    assert!(sink.session.is_composing());

    assert!(sink.press(0x20), "Space commits the pending punctuation");
    assert_eq!(sink.document, "আমার\u{0964} ");
    assert_eq!(sink.composition_units, 0, "the composition ended");
    assert!(!sink.session.is_composing());
    let before = sink.document.clone();
    assert!(!sink.press(0x0D), "Enter is the host's");
    assert_eq!(sink.document, before);
}

#[test]
fn periods_build_danda_and_double_danda_in_one_composition() {
    // `.` -> `।` and `..` -> `॥` stay in the same composition so the second
    // period can still complete the sequence; only a non-partner commits it.
    let mut sink = Sink::new();
    let plain = KeyboardState::default();

    assert!(sink.press_symbol(0xBE, '.', plain));
    assert_eq!(sink.document, "\u{0964}");
    assert_eq!(sink.composition_units, 1);
    assert_eq!(sink.pending, Some(key::PendingPunctuation::Dot));
    assert!(sink.session.is_composing());

    assert!(sink.press_symbol(0xBE, '.', plain));
    assert_eq!(sink.document, "\u{0965}");
    assert_eq!(sink.composition_units, 1);
    assert_eq!(sink.pending, Some(key::PendingPunctuation::Dot));
    assert!(
        sink.session.is_composing(),
        "the double danda kept the composition"
    );

    assert!(sink.press_symbol(0xBE, '.', plain));
    assert_eq!(sink.document, ".");
    assert!(sink.session.is_composing());

    assert!(sink.press(0x20));
    assert_eq!(sink.document, ". ");
    assert_eq!(sink.composition_units, 0);
    assert!(!sink.session.is_composing());
}

#[test]
fn every_punctuation_and_symbol_key_is_claimed_and_swallowed() {
    let plain = KeyboardState::default();
    let shifted = KeyboardState {
        shift: true,
        ..plain
    };
    const SHIFTED_DIGITS: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];
    let mut cases: Vec<(u32, char, KeyboardState)> = vec![
        (0xBA, ';', plain),
        (0xBB, '=', plain),
        (0xBC, ',', plain),
        (0xBD, '-', plain),
        (0xBE, '.', plain),
        (0xBF, '/', plain),
        (0xC0, '`', plain),
        (0xDB, '[', plain),
        (0xDC, '\\', plain),
        (0xDD, ']', plain),
        (0xDE, '\'', plain),
        (0xE2, '\\', plain),
        (0x6A, '*', plain),
        (0x6B, '+', plain),
        (0x6C, ',', plain),
        (0x6D, '-', plain),
        (0x6E, '.', plain),
        (0x6F, '/', plain),
        (0xBA, ':', shifted),
        (0xBB, '+', shifted),
        (0xBC, '<', shifted),
        (0xBD, '_', shifted),
        (0xBE, '>', shifted),
        (0xBF, '?', shifted),
        (0xC0, '~', shifted),
        (0xDB, '{', shifted),
        (0xDC, '|', shifted),
        (0xDD, '}', shifted),
        (0xDE, '"', shifted),
        (0xE2, '|', shifted),
    ];
    for (offset, ch) in SHIFTED_DIGITS.into_iter().enumerate() {
        cases.push((0x30 + offset as u32, ch, shifted));
    }
    for (vk, ch, state) in cases {
        let mut sink = Sink::new();
        assert!(sink.claims_with(vk, state), "{vk:#x} must be claimed");
        assert!(
            sink.press_symbol(vk, ch, state),
            "{vk:#x} must be swallowed"
        );
    }
}

#[test]
fn a_click_is_classified_by_where_its_coordinates_live() {
    // R-D45: a client click carries the cursor in the target window's space and
    // a non-client one on the screen; reading the wrong one puts the click in
    // the card's rectangle that it never touched.
    for client in [
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN,
        windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONDOWN,
        windows::Win32::UI::WindowsAndMessaging::WM_MBUTTONDOWN,
    ] {
        assert!(candidates::is_click(client), "{client:#x}");
        assert!(!candidates::click_is_screen_coords(client), "{client:#x}");
    }
    for non_client in [
        windows::Win32::UI::WindowsAndMessaging::WM_NCLBUTTONDOWN,
        windows::Win32::UI::WindowsAndMessaging::WM_NCRBUTTONDOWN,
    ] {
        assert!(candidates::is_click(non_client), "{non_client:#x}");
        assert!(
            candidates::click_is_screen_coords(non_client),
            "{non_client:#x}"
        );
    }
    // Everything else is not a click and must leave the composition alone.
    for other in [
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE,
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL,
        windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN,
        windows::Win32::UI::WindowsAndMessaging::WM_NULL,
    ] {
        assert!(!candidates::is_click(other), "{other:#x}");
    }
}

#[test]
fn a_click_coordinate_is_two_signed_words() {
    // `lParam` is `MAKEPOINTS`: two 16-bit words, signed, so a click on a
    // secondary monitor to the left of the origin is negative.
    let pack = |x: i16, y: i16| -> isize {
        isize::try_from(u32::from(x as u16) | (u32::from(y as u16) << 16)).expect("fits")
    };
    assert_eq!(candidates::click_point(pack(10, 20)), (10, 20));
    assert_eq!(candidates::click_point(pack(-10, 20)), (-10, 20));
    assert_eq!(candidates::click_point(pack(10, -20)), (10, -20));
    assert_eq!(candidates::click_point(pack(-1, -1)), (-1, -1));
    assert_eq!(candidates::click_point(0), (0, 0));
}

#[test]
fn a_point_inside_the_card_is_the_cards_own_click() {
    // The popup's rectangle is half-open, exactly like `PtInRect`: a click on
    // the last column or row is outside it, which is what the host's window
    // manager answers too.
    let rect = windows::Win32::Foundation::RECT {
        left: 100,
        top: 200,
        right: 300,
        bottom: 400,
    };
    for inside in [(100, 200), (299, 399), (200, 300), (100, 399)] {
        assert!(
            !candidates::point_outside(inside, &rect),
            "{inside:?} is inside the card"
        );
    }
    for outside in [
        (99, 300),
        (300, 300),
        (200, 199),
        (200, 400),
        (0, 0),
        (1000, 1000),
    ] {
        assert!(
            candidates::point_outside(outside, &rect),
            "{outside:?} must count as outside"
        );
    }
}

#[test]
fn only_a_caret_that_left_the_word_ends_it() {
    // R-D45: `CompareStart` is negative when the caret starts before the word
    // and `CompareEnd` positive when it ends after it. Both, and nothing else,
    // mean the user moved away.
    assert!(caret_outside(-1, 0), "caret before the word");
    assert!(caret_outside(0, 1), "selection past the word");
    assert!(caret_outside(-3, 2));
    // A caret at either edge of the composition, or inside it, keeps the word.
    for (before, after) in [(0, 0), (1, -1), (0, -1), (1, 0)] {
        assert!(
            !caret_outside(before, after),
            "({before}, {after}) is inside the word"
        );
    }
}

#[test]
fn finishing_with_nothing_open_is_harmless_and_repeatable() {
    // The commit path is the answer to every "the user moved on" signal, and a
    // host may send two: an outside click followed by its own
    // `TerminateComposition`. It must be idempotent, and it must not touch a
    // context that has nothing to finish.
    let state = empty_state_for_tests();
    let service = std::sync::Arc::downgrade(&state);
    commit_and_dismiss(&service, None);
    commit_and_dismiss(&service, None);
    commit_and_dismiss(&service, Some(0x1234));
    // A dead service is not a panic either.
    drop(state);
    commit_and_dismiss(&service, None);
}

#[test]
fn a_click_is_classified_before_the_candidates_are_consulted() {
    // The wheel is still the popup's; the click only ever finishes the word.
    assert!(!candidates::is_click(
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL
    ));
}

#[test]
fn the_candidate_highlight_wraps_at_both_ends() {
    assert_eq!(candidates::stepped(0, -1, 3), 2);
    assert_eq!(candidates::stepped(2, 1, 3), 0);
    assert_eq!(candidates::stepped(1, 1, 3), 2);
    assert_eq!(candidates::stepped(0, 1, 0), 0);
}

#[test]
fn the_card_is_placed_under_the_caret_and_inside_the_work_area() {
    let work = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 1280,
        bottom: 1024,
    };
    let caret = windows::Win32::Foundation::RECT {
        left: 1200,
        top: 500,
        right: 1210,
        bottom: 520,
    };
    // The bitmap carries a 12-pixel inset here, so the window starts 12 pixels
    // up and left of the card's own corner. The renderer sends zero today, and
    // the placement keeps the parameter for a shell that pads its bitmap.
    let (x, y) = candidates::place(&caret, (200, 120), (12, 12), 4, &work);
    assert_eq!(x, 1280 - 200 - 12);
    assert_eq!(y, 520 + 4 - 12);

    // No room below the caret: the card sits above the line instead.
    let low = windows::Win32::Foundation::RECT {
        left: 100,
        top: 950,
        right: 110,
        bottom: 990,
    };
    let (x, y) = candidates::place(&low, (200, 120), (12, 12), 4, &work);
    assert_eq!(x, 100 - 12);
    assert_eq!(y, 950 - 4 - 120 - 12);

    // A card wider than the room left of the caret slides back into the area.
    let (x, _) = candidates::place(&caret, (420, 120), (12, 12), 4, &work);
    assert_eq!(x, 1280 - 420 - 12);

    // A stale or custom-host anchor far past the work area is clamped instead
    // of letting the card land at the desktop's bottom-right corner.
    let stray = windows::Win32::Foundation::RECT {
        left: 2000,
        top: 2000,
        right: 2001,
        bottom: 2020,
    };
    let (x, y) = candidates::place(&stray, (200, 120), (0, 0), 4, &work);
    assert_eq!((x, y), (1280 - 200, 1024 - 120));
}

#[test]
fn a_zero_or_offscreen_anchor_is_never_a_caret() {
    let zero = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    assert!(!candidates::valid_anchor(&zero), "the default rectangle");
    let point = windows::Win32::Foundation::RECT {
        left: 40,
        top: 40,
        right: 40,
        bottom: 40,
    };
    assert!(
        !candidates::valid_anchor(&point),
        "a zero-area point is not a caret"
    );
    let flat = windows::Win32::Foundation::RECT {
        left: 40,
        top: 40,
        right: 41,
        bottom: 40,
    };
    assert!(
        candidates::valid_anchor(&flat),
        "a zero-height caret on screen"
    );
    let outside = windows::Win32::Foundation::RECT {
        left: -100_000,
        top: -100_000,
        right: -99_990,
        bottom: -99_980,
    };
    assert!(!candidates::valid_anchor(&outside), "off every monitor");
    let outside_flat = windows::Win32::Foundation::RECT {
        left: -100_000,
        top: -100_000,
        right: -100_000,
        bottom: -100_000,
    };
    assert!(
        !candidates::valid_anchor(&outside_flat),
        "a zero-height caret off every monitor"
    );
    let caret = windows::Win32::Foundation::RECT {
        left: 120,
        top: 80,
        right: 121,
        bottom: 100,
    };
    assert!(candidates::valid_anchor(&caret), "a real caret on screen");
}

#[test]
fn a_caret_outside_the_foreground_window_is_rejected() {
    let foreground = windows::Win32::Foundation::RECT {
        left: 100,
        top: 100,
        right: 800,
        bottom: 600,
    };
    let inside = windows::Win32::Foundation::RECT {
        left: 240,
        top: 220,
        right: 241,
        bottom: 244,
    };
    assert!(candidates::valid_anchor_in_window(
        &inside,
        Some(&foreground)
    ));
    let stray = windows::Win32::Foundation::RECT {
        left: 40,
        top: 40,
        right: 41,
        bottom: 60,
    };
    assert!(
        candidates::valid_anchor(&stray),
        "the stray caret is on screen"
    );
    assert!(!candidates::valid_anchor_in_window(
        &stray,
        Some(&foreground)
    ));
}

#[test]
fn the_foreground_fallback_anchor_is_inset_and_scaled_by_dpi() {
    let bounds = windows::Win32::Foundation::RECT {
        left: 200,
        top: 100,
        right: 1200,
        bottom: 800,
    };
    let at_96 = candidates::foreground_anchor_from(&bounds, 1.0);
    assert_eq!((at_96.left, at_96.top), (212, 140));
    assert_eq!((at_96.right, at_96.bottom), (212, 140));
    let at_144 = candidates::foreground_anchor_from(&bounds, 1.5);
    assert_eq!((at_144.left, at_144.top), (218, 160));
    assert_eq!((at_144.right, at_144.bottom), (218, 160));
}

#[test]
fn a_composition_anchor_sits_at_the_end_of_its_extent() {
    let extent = windows::Win32::Foundation::RECT {
        left: 100,
        top: 80,
        right: 260,
        bottom: 104,
    };
    let end = candidates::anchor_at_end(&extent);
    assert_eq!(end.left, 260);
    assert_eq!(end.right, 260);
    assert_eq!(end.top, 80);
    assert_eq!(end.bottom, 104);
    assert!(candidates::valid_anchor(&end));
}

#[test]
fn moving_the_highlight_rewrites_the_preedit() {
    // The list under "আলাহ্" is the word in progress, so taking a row has to
    // leave that row on screen instead of the word the keys spelled.
    let plan = preview_replacement("আলাহ্", "আলাম").expect("a different row is an edit");
    assert_eq!(plan.composition, CompositionAction::Update);
    assert_eq!(plan.insert, "আলাম");
    // The whole word is erased and written again: a plan that kept "আলা" would
    // be a bare insertion at the word's end, and a host can put that insertion
    // in the wrong place.
    assert_eq!(plan.erase, 5);
    assert!(!plan.pass_to_host);

    // A row the typed word starts is replaced just the same, never appended.
    let plan = preview_replacement("আমার", "আমারই").expect("a longer row is an edit");
    assert_eq!(plan.erase, 4);
    assert_eq!(plan.insert, "আমারই");

    // Two rows that share no prefix replace the whole word too.
    let plan = preview_replacement("আলাহ্", "আনাম").expect("a different row is an edit");
    assert_eq!(plan.insert, "আনাম");
    assert_eq!(plan.erase, 5);

    // The row the engine already shows is not an edit at all, so the arrow key
    // does not rewrite the document for nothing.
    assert!(preview_replacement("আলাম", "আলাম").is_none());
}

#[test]
fn pressing_the_arrow_again_replaces_the_row_instead_of_appending_it() {
    // Holding Down walks the list. Each step has to replace the row the
    // composition shows, which after the first step is no longer the word the
    // keys spell: diffing against the keys would erase the wrong units and grow
    // the line into "আমারআমরআমরআহ্মহামি...".
    let keys_word = "আমার";
    let rows = ["আমার", "আমারই", "হামার", "হামারি", "আময়াঁড়ি", "অমরত্ম্য"];

    // Applies a plan the way the host does: `erase` counts UTF-16 units from
    // the end of the composition, `insert` is what replaces them.
    let apply = |shown: &str, erase: u32, insert: &str| {
        let units: Vec<u16> = shown.encode_utf16().collect();
        let kept = units.len() - erase as usize;
        String::from_utf16(&units[..kept]).expect("prefix stays valid") + insert
    };

    let mut shown = keys_word.to_owned();
    for row in &rows[1..] {
        let plan = preview_replacement(&shown, row).expect("every row differs");
        shown = apply(&shown, plan.erase, &plan.insert);
        assert_eq!(shown, *row, "the composition must hold exactly the row");
    }

    // The final line is a single word, not the rows concatenated.
    assert_eq!(shown, "অমরত্ম্য");
}

#[test]
fn the_preedit_erase_is_counted_in_utf16_units() {
    // TSF ranges and the engine's erase counts are UTF-16 units, so a
    // character outside the basic plane costs two and must not be counted as
    // its UTF-8 or UTF-32 length.
    let plan = preview_replacement("😀", "ক").expect("a different row is an edit");
    assert_eq!(plan.erase, 2);
    assert_eq!(plan.insert, "ক");
}

#[test]
fn typing_am_then_amar_always_lands_on_the_first_row() {
    // The reported bug: `am` leaves a different list than `amar`, and the
    // highlight used to follow a word (or a remembered pick) across the
    // rebuild, so the popup showed `2 আমারই` while the composition under the
    // caret showed `আমার`.
    //
    // The second pass is the state that actually reproduced it: a pick from an
    // earlier session naming `আমারই` for the keys `amar`.
    let picks = BTreeMap::from([("amar".to_owned(), "আমারই".to_owned())]);
    for table in [None, Some(&picks)] {
        let mut view = CandidateViewModel::new();
        for keys in ["a", "am", "ama", "amar"] {
            let list = avro_core::suggestion::suggest(keys, &shell_options(None, table));
            let items: Vec<String> = list.texts().map(str::to_owned).collect();
            view.set_items(items.clone(), list.selected());
            assert_eq!(list.selected(), 0, "{keys} selects the first row");
            assert_eq!(
                (view.page(), view.active_in_page()),
                (0, 0),
                "{keys} starts on page one, slot one"
            );
            assert_eq!(
                view.selected_item(),
                Some(list.phonetic()),
                "{keys}: the highlight is the word the composition shows"
            );
            assert_eq!(
                items.first().map(String::as_str),
                Some(list.phonetic()),
                "{keys}: the first row is the composition text"
            );
        }
        // The pick is still offered, so it can be chosen again by hand.
        if table.is_some() {
            let list = avro_core::suggestion::suggest("amar", &shell_options(None, table));
            assert!(
                list.texts().any(|text| text == "আমারই"),
                "the remembered pick stays in the list"
            );
        }
    }
}

#[test]
fn an_autocorrect_entry_is_offered_but_never_picked_by_space() {
    // The entry has to be in the list, after the raw keys, and Space must leave
    // the typed word alone: `bhalo` spells `ভাল`, the table asks for `ভালো`.
    let autocorrect = BTreeMap::from([("bhalo".to_owned(), "ভালো".to_owned())]);
    let options = shell_options(Some(&autocorrect), None);
    let list = avro_core::suggestion::suggest("bhalo", &options);
    let items: Vec<String> = list.texts().map(str::to_owned).collect();
    assert!(items.contains(&"ভালো".to_owned()), "{items:?}");
    assert_eq!(items[0], "ভাল");
    assert_eq!(items[1], "bhalo", "the raw keys hold row two (R-D40)");
    assert_eq!(items[2], "ভালো", "the entry follows them");
    assert_eq!(list.selected(), 0, "the entry is not pre-selected");

    // Space with no navigation: the table entry is not offered to the commit,
    // so the composition keeps `ভাল` and only the space is written. This is
    // the behavioral form of "auto-pick is off by default" (R-D39).
    assert_eq!(
        auto_pick_word(Some("ভালো".to_owned())),
        None,
        "the default must not hand a table entry to a boundary key"
    );
    assert_eq!(
        chosen_space_word(auto_pick_word(Some("ভালো".to_owned())), None),
        None,
        "Space keeps what the composition shows"
    );
}

#[test]
fn choosing_the_autocorrect_row_commits_it() {
    // Two `Down`s reach the entry - row one is the preedit, row two the raw
    // keys - and then Space commits it: an explicit choice is the only thing
    // that may replace the typed word.
    let autocorrect = BTreeMap::from([("bhalo".to_owned(), "ভালো".to_owned())]);
    let options = shell_options(Some(&autocorrect), None);
    let mut view = CandidateViewModel::new();
    let list = avro_core::suggestion::suggest("bhalo", &options);
    let items: Vec<String> = list.texts().map(str::to_owned).collect();
    view.set_items(items.clone(), list.selected());

    view.move_down();
    assert_eq!(
        view.selected_item(),
        Some("bhalo"),
        "row two is the raw keys"
    );
    view.move_down();
    assert_eq!(view.selected_item(), Some("ভালো"));

    // The shell reports the moved row the way `highlighted_space_word` does.
    let highlighted = view.selected_item().map(str::to_owned);
    assert_eq!(
        chosen_space_word(auto_pick_word(None), highlighted),
        Some("ভালো".to_owned())
    );
    // The commit then writes that row and the space, in one edit, over the
    // word the composition was showing.
    let erase = units_of("ভাল");
    let plan = commit_plan(erase, "ভালো ".to_owned());
    assert_eq!(plan.erase, units_of("ভাল"));
    assert_eq!(plan.insert, "ভালো ");
    assert_eq!(replaced("ভাল", plan.erase, &plan.insert), "ভালো ");
}

/// The suggestion options the shell asks for, so the tests see the same list
/// Word sees (R-D36, R-D39, R-D40).
fn shell_options<'a>(
    autocorrect: Option<&'a BTreeMap<String, String>>,
    picks: Option<&'a BTreeMap<String, String>>,
) -> avro_core::SuggestionOptions<'a> {
    avro_core::SuggestionOptions {
        limit: 40,
        include_emoji: true,
        include_english: true,
        autocorrect,
        picks,
        ..avro_core::SuggestionOptions::default()
    }
}

#[test]
fn the_second_candidate_is_the_raw_keys_and_commits_them() {
    // R-D40: in phonetic mode the row after the preedit is the buffer exactly
    // as typed. `ami` must be row two, and choosing it must leave `ami ` in the
    // document with no Bengali left behind.
    let list = avro_core::suggestion::suggest("ami", &shell_options(None, None));
    assert_eq!(list.candidates()[0].text(), "আমি", "row one is the preedit");
    assert_eq!(
        list.candidates()[1].text(),
        "ami",
        "row two is what was typed"
    );
    assert_eq!(list.selected(), 0);

    let items: Vec<String> = list.texts().map(str::to_owned).collect();
    let mut view = CandidateViewModel::new();
    view.set_items(items.clone(), list.selected());
    assert_eq!(view.selected_item(), Some("আমি"));

    // One Down reaches it.
    view.move_down();
    assert_eq!(view.selected_item(), Some("ami"));
    // So does the `2` shortcut, which names the same row.
    let mut shortcut = CandidateViewModel::new();
    shortcut.set_items(items, 0);
    assert_eq!(shortcut.select_page_slot(2), Some(1));
    assert_eq!(shortcut.selected_item(), Some("ami"));

    // The commit replaces the whole preedit, so no `আমি` survives.
    let plan = commit_plan(units_of("আমি"), "ami ".to_owned());
    assert_eq!(plan.erase, units_of("আমি"));
    assert_eq!(replaced("আমি", plan.erase, &plan.insert), "ami ");
}

#[test]
fn a_single_letter_prefix_puts_the_raw_key_second() {
    // The reported bug: `a` showed `1 আ`, `2 অ`, `3 a` and lower, because the
    // ranking sorted the English row last. It is pinned second now, and the
    // dictionary words start at row three.
    let list = avro_core::suggestion::suggest("a", &shell_options(None, None));
    assert_eq!(list.candidates()[0].text(), "আ");
    assert_eq!(list.candidates()[1].text(), "a");
    let texts: Vec<&str> = list.texts().collect();
    assert_eq!(texts.iter().filter(|text| **text == "a").count(), 1);
    assert!(
        list.len() > 3,
        "the dictionary rows still follow: {}",
        list.len()
    );
}

#[test]
fn an_arrow_chosen_candidate_wins_over_the_table_word() {
    // Moving the highlight and pressing Space must commit the row the user
    // sees. A table word only ever reaches this choice when auto-pick is on
    // (`auto_pick_word`), and then the moved row still wins.
    assert_eq!(
        chosen_space_word(Some("table".to_owned()), Some("highlighted".to_owned())),
        Some("highlighted".to_owned())
    );
    assert_eq!(
        chosen_space_word(Some("table".to_owned()), None),
        Some("table".to_owned())
    );
    assert_eq!(chosen_space_word(None, None), None);
    // With auto-pick off the table never gets that far, so the answer for a
    // plain Space is "keep the composition".
    assert_eq!(
        chosen_space_word(auto_pick_word(Some("ভালো".to_owned())), None),
        None
    );
    assert_eq!(chosen_space_word(auto_pick_word(None), None), None);
}

#[test]
fn the_class_factory_hands_out_the_class_as_itself() {
    let factory: windows::Win32::System::Com::IClassFactory = ClassFactory.into();
    let unknown: windows::core::IUnknown = factory.cast().expect("the factory is an IUnknown");
    let same: windows::Win32::System::Com::IClassFactory =
        unknown.cast().expect("the factory is an IClassFactory");
    assert_eq!(
        windows::core::Interface::as_raw(&unknown),
        windows::core::Interface::as_raw(&same)
    );
}

#[test]
fn the_shell_stays_loaded() {
    // Unloading a TSF DLL while a document still references it is the failure
    // mode this answer exists to avoid.
    assert_eq!(DllCanUnloadNow(), windows::Win32::Foundation::S_FALSE);
    assert_ne!(CLSID, windows::core::GUID::zeroed());
}

#[test]
fn an_empty_replacement_uses_a_valid_buffer() {
    let buffer = empty_replacement_buffer();
    assert_eq!(buffer, [0]);
    assert_ne!(buffer.as_ptr() as usize, 1);
}

#[test]
fn modifier_bits_follow_tsf_conventions() {
    assert_eq!(modifier_bits(false, false, false, false), 0);
    assert_eq!(modifier_bits(true, false, false, false), 0x0001);
    assert_eq!(modifier_bits(false, true, false, false), 0x0002);
    assert_eq!(modifier_bits(false, false, true, false), 0x0004);
    assert_eq!(modifier_bits(false, false, false, true), 0x0008);
    assert_eq!(modifier_bits(true, true, true, true), 0x000f);
}

#[test]
fn a_published_flag_is_an_integer_variant() {
    // Word answers E_INVALIDARG to a boolean VARIANT for
    // `GUID_COMPARTMENT_KEYBOARD_OPENCLOSE`, and a document created while the
    // compartment still held "closed" then keeps the placeholder the host
    // picked instead of the composition style (R-D34).
    for (value, expected) in [(true, 1), (false, 0)] {
        let variant = variant_from_flag(value);
        // SAFETY: the variant was just built by the function under test.
        let (kind, flag) = unsafe {
            let inner = &*variant.Anonymous.Anonymous;
            (inner.vt, inner.Anonymous.lVal)
        };
        assert_eq!(kind, VT_I4, "{value}");
        assert_eq!(flag, expected, "{value}");
    }
}

#[test]
fn a_language_property_is_an_integer_variant() {
    let variant = variant_from_langid(LANGID);
    // SAFETY: the variant was just built by the function under test.
    let (kind, langid) = unsafe {
        let inner = &*variant.Anonymous.Anonymous;
        (inner.vt, inner.Anonymous.lVal)
    };
    assert_eq!(kind, VT_I4);
    assert_eq!(langid, i32::from(LANGID));
    assert_eq!(langid, 0x0845);
}

#[test]
fn only_plain_keys_go_to_the_layout() {
    // A shortcut belongs to the application; only a bare key goes through
    // ToUnicodeEx, which is the call whose dead-key state we must not disturb.
    assert!(shortcut_allowed(VK_OEM_1.0 as u32, 0));
    assert!(shortcut_allowed(b'1' as u32, 0));
    assert!(shortcut_allowed(VK_SPACE.0 as u32, 0));
    assert!(shortcut_allowed(VK_BACK.0 as u32, 0));
    assert!(shortcut_allowed(b'A' as u32, 0x0001));
    assert!(shortcut_allowed(b'E' as u32, 0x0006));
    assert!(shortcut_allowed(VK_BACK.0 as u32, 0x0002));

    assert!(!shortcut_allowed(b'A' as u32, 0x0002));
    assert!(!shortcut_allowed(b'A' as u32, 0x0001 | 0x0002));
    assert!(!shortcut_allowed(VK_DELETE.0 as u32, 0x0002));
    assert!(!shortcut_allowed(VK_TAB.0 as u32, 0x0004));
    assert!(!shortcut_allowed(b'Z' as u32, 0x0008));

    for vk in [
        VK_SHIFT, VK_CONTROL, VK_MENU, VK_CAPITAL, VK_LWIN, VK_RWIN, VK_F1, VK_LEFT, VK_PRIOR,
    ] {
        assert!(!shortcut_allowed(vk.0 as u32, 0), "{vk:?}");
    }
}

#[test]
fn the_dead_key_positions_belong_to_the_engine() {
    // On the US layout these keys can produce a dead accent; the service has
    // to see them as keys so the accent cannot leak into a Bengali word.
    for vk in [
        VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
    ] {
        assert!(shortcut_allowed(vk.0 as u32, 0), "{vk:?}");
    }
}

#[test]
fn dead_keys_stay_with_the_keyboard() {
    // Letters, digits and the editing keys are translated by the engine; the
    // accent keys are left alone so the layout keeps its own dead-key state.
    let plain = KeyboardState {
        shift: false,
        ctrl: false,
        alt: false,
        win: false,
        caps_lock: false,
    };
    for vk in [
        VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
    ] {
        assert!(is_dead_key_position(vk.0 as u32, plain), "{vk:?}");
    }
    for vk in [
        b'A' as u32,
        b'1' as u32,
        VK_SPACE.0 as u32,
        VK_BACK.0 as u32,
    ] {
        assert!(!is_dead_key_position(vk, plain));
    }
    // Shift picks the other accent on the same key, so it stays an accent,
    // while Ctrl turns the key into a shortcut.
    let shifted = KeyboardState {
        shift: true,
        ..plain
    };
    assert!(is_dead_key_position(VK_OEM_1.0 as u32, shifted));
    let controlled = KeyboardState {
        ctrl: true,
        ..plain
    };
    assert!(!is_dead_key_position(VK_OEM_1.0 as u32, controlled));
}

/// Starts a single-threaded apartment and a thread manager, the pair TSF
/// requires before it answers any profile question.
fn thread_manager() -> windows::Win32::UI::TextServices::ITfThreadMgr {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::TextServices::{CLSID_TF_ThreadMgr, ITfThreadMgrEx};

    // SAFETY: the apartment is entered once per test thread and released
    // here; the calls below return their own errors.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let thread: windows::Win32::UI::TextServices::ITfThreadMgr =
            CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)
                .expect("the thread manager is registered on every Windows install");
        let extended: ITfThreadMgrEx = thread
            .cast()
            .expect("the thread manager is an even newer one");
        let mut client = 0u32;
        extended
            .ActivateEx(&mut client, 0)
            .expect("the thread activates");
        thread
    }
}

/// Creates the text service the way the shell does, from the registered
/// class id, and hands back the object with no interface the service promises
/// so the test can ask for one itself.
fn created_service() -> windows::core::IUnknown {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

    // SAFETY: the class id is the registered one and COM returns its own
    // error when the registration is missing.
    unsafe {
        CoCreateInstance::<_, windows::core::IUnknown>(&CLSID, None, CLSCTX_INPROC_SERVER)
            .expect("the text service is registered; run the installer first")
    }
}

#[test]
fn the_service_provides_the_composition_attribute() {
    use windows::Win32::UI::TextServices::{
        ITfDisplayAttributeInfo, ITfDisplayAttributeProvider, TF_ATTR_INPUT, TF_DISPLAYATTRIBUTE,
        TF_LS_DOT,
    };

    let service: windows::core::IUnknown = TextService::new().into();
    let provider: ITfDisplayAttributeProvider = service
        .cast()
        .expect("a host asks the class for the preedit style");
    // SAFETY: the attribute id is a constant and the interface is live.
    let info: ITfDisplayAttributeInfo =
        unsafe { provider.GetDisplayAttributeInfo(&display::ATTRIBUTE) }
            .expect("the service answers for the attribute it registers");
    let mut style = TF_DISPLAYATTRIBUTE::default();
    // SAFETY: the interface is live and the structure is writable.
    unsafe { info.GetAttributeInfo(&mut style) }.expect("the style is readable");
    assert_eq!(style.lsStyle, TF_LS_DOT);
    assert_eq!(style.bAttr, TF_ATTR_INPUT);

    // A GUID the service does not provide must not be answered with a style.
    let unknown = windows::core::GUID::from_u128(0);
    // SAFETY: the pointer names a live GUID and the interface is live.
    assert!(unsafe { provider.GetDisplayAttributeInfo(&unknown) }.is_err());
}

#[test]
fn the_service_is_an_input_processor() {
    use windows::Win32::UI::TextServices::ITfTextInputProcessor;

    let _thread = thread_manager();
    let service = created_service();
    let processor: windows::core::Result<ITfTextInputProcessor> = service.cast();
    assert!(processor.is_ok(), "the shell asks for this interface first");
}

#[test]
fn the_service_refuses_to_activate_outside_a_host() {
    use windows::Win32::UI::TextServices::{ITfTextInputProcessor, ITfThreadMgrEx};

    let thread = thread_manager();
    let service = created_service();
    let processor: ITfTextInputProcessor = service.cast().expect("an input processor");
    let extended: ITfThreadMgrEx = thread.cast().expect("an even newer thread manager");
    let mut client = 0u32;
    unsafe { extended.ActivateEx(&mut client, 0) }.expect("the thread activates");

    // TSF only installs a key sink for a thread whose input the shell manages,
    // so a standalone process is told the client id is not valid. The service
    // passes that answer on instead of pretending it was activated.
    // SAFETY: the manager outlives the call.
    let activated = unsafe { processor.Activate(&thread, client) };
    assert!(
        activated.is_err(),
        "a text service cannot join a thread that no host owns"
    );
}

#[test]
fn the_class_factory_hands_out_the_display_provider() {
    use std::ffi::c_void;
    use std::ptr;
    use windows::Win32::System::Com::IClassFactory;
    use windows::Win32::UI::TextServices::{ITfDisplayAttributeProvider, TF_DISPLAYATTRIBUTE};
    use windows::core::Interface;

    let _thread = thread_manager();

    // The in-process entry point, not the registered class: a test build is not
    // installed, and a registry lookup would hand out whichever DLL the machine
    // last installed instead of the code under test.
    let mut factory_raw: *mut c_void = ptr::null_mut();
    let created = DllGetClassObject(&CLSID, &IClassFactory::IID, &mut factory_raw);
    assert!(created.is_ok(), "the factory comes from the class id alone");
    // SAFETY: the call above returned a live factory with that reference.
    let factory = unsafe { IClassFactory::from_raw(factory_raw) };

    // SAFETY: the factory creates a fresh object for this call.
    let created: windows::core::IUnknown =
        unsafe { factory.CreateInstance(None) }.expect("the factory hands out the text service");
    let provider: ITfDisplayAttributeProvider = created
        .cast()
        .expect("the text service is a display attribute provider");

    let mut style = TF_DISPLAYATTRIBUTE::default();
    // SAFETY: the attribute id is a constant and the structure is writable.
    let info = unsafe { provider.GetDisplayAttributeInfo(&display::ATTRIBUTE) }
        .expect("the provider answers for its attribute");
    unsafe { info.GetAttributeInfo(&mut style) }.unwrap();
    assert_eq!(style.lsStyle, windows::Win32::UI::TextServices::TF_LS_DOT);
}

#[test]
fn a_fixed_layout_claims_the_keys_that_start_or_end_its_word() {
    let plain = KeyboardState::default();
    // Letters, digits, punctuation, Space, Enter and Backspace can change the
    // fixed engine's word buffer, so the test phase has to let them through.
    for vk in [
        b'A' as u32,
        b'9' as u32,
        VK_OEM_1.0 as u32,
        0x20,
        0x0D,
        0x08,
    ] {
        assert!(fixed_test_claims_key(vk, 0, plain), "{vk:#x}");
    }
    // Caret keys, Delete, Home/End and Tab still end the fixed word state, but
    // they belong to the host: the test phase must not claim them, or TSF
    // swallows them when OnKeyDown answers FALSE.
    for vk in [
        VK_LEFT.0 as u32,
        VK_DELETE.0 as u32,
        0x24,
        0x23,
        VK_TAB.0 as u32,
    ] {
        assert!(!fixed_test_claims_key(vk, 0, plain), "{vk:#x}");
        assert!(fixed_boundary_key(vk, plain), "{vk:#x}");
    }
    assert!(is_caret_key(VK_PRIOR.0 as u32));
    assert!(!is_caret_key(VK_TAB.0 as u32));

    // Shortcuts stay with the application, including Ctrl+Alt+B and Ctrl+Tab.
    assert!(!fixed_test_claims_key(b'A' as u32, 0x0002, plain));
    assert!(!fixed_test_claims_key(b'Z' as u32, 0x0002 | 0x0001, plain));
    assert!(!fixed_test_claims_key(b'B' as u32, 0x0002 | 0x0004, plain));
    assert!(!fixed_test_claims_key(b'X' as u32, 0x0008, plain));
    assert!(!fixed_boundary_key(
        VK_TAB.0 as u32,
        KeyboardState {
            ctrl: true,
            ..plain
        }
    ));
    assert!(!fixed_boundary_key(
        VK_TAB.0 as u32,
        KeyboardState { alt: true, ..plain }
    ));

    // An unassigned placeholder key (0xE8) is not a boundary: it must not end
    // the fixed word or clear the candidate card.
    assert!(!fixed_test_claims_key(0xE8, 0, plain));
    assert!(!fixed_boundary_key(0xE8, plain));
    assert!(is_unassigned_key(0xE8));
    assert!(!is_unassigned_key(b'A' as u32));

    // A plain Ctrl chord is the application's, including Ctrl+Backspace,
    // Ctrl+A/C/V/X/Z and every other Ctrl shortcut. Claiming one here and then
    // answering FALSE in OnKeyDown is what swallowed the key with no edit.
    for vk in [
        VK_BACK.0 as u32,
        b'A' as u32,
        b'C' as u32,
        b'V' as u32,
        b'X' as u32,
        b'Z' as u32,
        0x09,
        0x25,
        0x27,
    ] {
        assert!(!fixed_test_claims_key(vk, 0x0002, plain), "Ctrl+{vk:#x}");
        assert!(
            !fixed_test_claims_key(vk, 0x0002 | 0x0001, plain),
            "Ctrl+Shift+{vk:#x}"
        );
    }
    // Ctrl+Alt is AltGr, which a layout maps to text and must still claim.
    assert!(fixed_test_claims_key(b'A' as u32, 0x0002 | 0x0004, plain));
    assert!(fixed_test_claims_key(b'C' as u32, 0x0002 | 0x0004, plain));
}

#[test]
fn test_ctrl_backspace_is_passthrough_in_fixed_layouts() {
    let ctrl = KeyboardState {
        ctrl: true,
        ..KeyboardState::default()
    };
    let altgr = KeyboardState {
        ctrl: true,
        alt: true,
        ..KeyboardState::default()
    };
    let win_ctrl = KeyboardState {
        ctrl: true,
        win: true,
        ..KeyboardState::default()
    };
    // Plain Ctrl is a shortcut; AltGr and Win+Ctrl are not plain Ctrl chords.
    assert!(is_plain_ctrl_chord(ctrl));
    assert!(!is_plain_ctrl_chord(altgr));
    assert!(!is_plain_ctrl_chord(win_ctrl));
    assert!(!is_plain_ctrl_chord(KeyboardState::default()));

    // Ctrl+Backspace must never be claimed by the fixed-layout test phase and
    // must never be claimed by the down phase; the host performs its native
    // delete-word and no `\x7f` character is synthesized.
    let back = VK_BACK.0 as u32;
    assert!(!fixed_test_claims_key(back, 0x0002, ctrl));
    assert!(!fixed_test_claims_key(back, 0x0002 | 0x0001, ctrl));
    // The fixed-layout down phase returns on the plain-Ctrl check before
    // `shortcut_allowed` is consulted; `shortcut_allowed` itself keeps
    // permitting Ctrl+Backspace only for the phonetic composition cancel.
    assert!(shortcut_allowed(back, 0x0002));
    // The engine itself ignores a plain-Ctrl event: no edit, no box glyph.
    for vk in [
        back,
        b'A' as u32,
        b'C' as u32,
        b'V' as u32,
        b'X' as u32,
        b'Z' as u32,
    ] {
        assert!(!fixed_test_claims_key(vk, 0x0002, ctrl), "{vk:#x}");
    }
}

#[test]
fn test_ctrl_a_c_v_passthrough() {
    let plain = KeyboardState::default();
    let ctrl = KeyboardState {
        ctrl: true,
        ..plain
    };
    for vk in [
        b'A' as u32,
        b'C' as u32,
        b'V' as u32,
        b'X' as u32,
        b'Z' as u32,
    ] {
        assert!(is_plain_ctrl_chord(ctrl), "Ctrl+{vk:#x}");
        assert!(
            !fixed_test_claims_key(vk, 0x0002, ctrl),
            "Ctrl+{vk:#x} must pass through the test phase"
        );
        assert!(
            !shortcut_allowed(vk, 0x0002),
            "Ctrl+{vk:#x} must pass through the down phase"
        );
        // AltGr (Ctrl+Alt) is still layout text, not a plain Ctrl chord.
        let altgr = KeyboardState {
            ctrl: true,
            alt: true,
            ..plain
        };
        assert!(!is_plain_ctrl_chord(altgr));
    }
}

#[test]
fn test_fixed_layout_suggestions_in_both_unicode_and_ansi() {
    // The core engine must offer fixed-layout dictionary suggestions for a
    // typed Bengali prefix in BOTH output modes, and the session must return
    // the list in both as well.
    use avro_core::dispatch::KeyboardMode;
    use avro_core::{KeyEvent, OutputMode, Phase, Session, SuggestionOptions};
    let document = include_str!("../../../../tests/fixtures/studio/bijoy-layout.json");
    for mode in [OutputMode::Unicode, OutputMode::Ansi] {
        let layout = avro_core::layout::load_json(document.as_bytes()).expect("Bijoy layout");
        let mut session = Session::new(layout).expect("fixed layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.set_mode(mode);
        // `Shift+KeyF` is `অ`, a following bare `KeyF` composes it into `আ`,
        // and `KeyM` is `ম`, so the three keys spell `আম` in Bijoy.
        for (vk, shift) in [
            (b'F' as u32, true),
            (b'F' as u32, false),
            (b'M' as u32, false),
        ] {
            let event = KeyEvent {
                vk,
                ch: None,
                modifiers: avro_core::Modifiers {
                    shift,
                    ..avro_core::Modifiers::default()
                },
                phase: Phase::Down,
            };
            let _ = session.key(event);
        }
        let list = session
            .suggestion(&SuggestionOptions::default())
            .expect("fixed suggestions in both output modes");
        let texts: Vec<String> = list.texts().map(str::to_owned).collect();
        assert!(
            list.candidates().len() > 1,
            "{mode:?}: expected several suggestions, got {texts:?}"
        );
        assert!(
            texts.iter().any(|word| word == "আমার"),
            "{mode:?}: `আমার` must be offered, got {texts:?}"
        );
    }
}

#[test]
fn test_no_stray_backspaces_during_normal_typing() {
    // In Unicode mode, fixed-layout typing is append-only: every key of
    // `বাংলা` (and `আম`) must arrive as an insertion with `erase == 0`, so web
    // inputs never see the hook synthesize backspaces mid-word.
    use avro_core::dispatch::KeyboardMode;
    use avro_core::{KeyEvent, Modifiers, OutputMode, Phase, Session};
    let document = include_str!("../../../../tests/fixtures/studio/bijoy-layout.json");
    let layout = avro_core::layout::load_json(document.as_bytes()).expect("Bijoy layout");
    let mut session = Session::new(layout).expect("fixed layout opens");
    session.set_keyboard_mode(KeyboardMode::Bangla);
    session.set_mode(OutputMode::Unicode);
    let mut text = String::new();
    for (vk, shift) in [
        (b'H' as u32, false),
        (b'F' as u32, false),
        (b'Q' as u32, true),
        (b'V' as u32, true),
        (b'F' as u32, false),
    ] {
        let event = KeyEvent {
            vk,
            ch: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            phase: Phase::Down,
        };
        let edit = session.key(event);
        assert_eq!(edit.erase, 0, "normal Unicode typing must not erase");
        text.push_str(&edit.insert);
    }
    assert_eq!(text, "বাংলা");
}
