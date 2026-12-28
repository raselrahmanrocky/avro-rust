//! Every rule section of an ANSI encoding document, run through the pipeline.
//!
//! `plan.md` maps each JSON section to the stage that executes it. This file
//! holds one fixture that defines every section with glyphs of its own, so the
//! expected bytes below show which stage produced them:
//!
//! * `PreReplacements` → the first pass,
//! * `FullFormReplacements` / a derived full form → greedy longest match,
//! * `ConsonantGroups` + `VowelRules` → the pre, main and post kar passes,
//! * `RfolaRules` + `RaPhalaGroups` → the r-phala choice and the post pass,
//! * `KarCorrections` and `PostReplacements` → the end of `FinalTouch`,
//! * `GroupKarCorrections` → the pairs appended to the post-replacement list,
//! * `#$XXXX` and `#{A_Name}` → resolved once, while parsing.
//!
//! The seven shipped documents and their Delphi captures are checked too, but
//! they are the owner's external assets, so those tests stand down when the
//! files are absent (the same assumption `mapping_files.rs` makes).

use std::path::PathBuf;

use avro_ansi::delphi::convert_with;
use avro_ansi::mapping::Mapping;
use avro_ansi::{load_ansi_encoding_from_path, load_encoding_from_json};

/// The converter dialog's pipeline, which runs every table-driven stage.
fn convert(mapping: &Mapping, text: &str) -> String {
    convert_with(mapping, text)
}

/// One document with every section populated by distinctive glyphs.
const FIXTURE: &str = r##"{
    "Metadata": { "Encoding": "ANSI schema test", "Type": "ANSI Encoding", "Version": "1.0" },
    "Constants": {
        "Consonants": {
            "A_K":   { "UnicodeKey": "#$0995", "Value": "K" },
            "A_Kh":  { "UnicodeKey": "#$0996", "Value": "L" },
            "A_G":   { "UnicodeKey": "#$0997", "Value": "G" },
            "A_T":   { "UnicodeKey": "#$09A4", "Value": "T" },
            "A_N":   { "UnicodeKey": "#$09A8", "Value": "N" },
            "A_M":   { "UnicodeKey": "#$09AE", "Value": "g" },
            "A_R":   { "UnicodeKey": "#$09B0", "Value": "R" },
            "A_RR":  { "UnicodeKey": "#$09DC", "Value": "Q" }
        },
        "VowelsAndKars": {
            "A_UKar1":   { "UnicodeKey": "#$09C1", "Value": "a" },
            "A_UKar2":   { "UnicodeKey": "#$09C1", "Value": "b" },
            "A_UKar3":   { "UnicodeKey": "#$09C1", "Value": "c" },
            "A_UKar4":   { "UnicodeKey": "#$09C1", "Value": "d" },
            "A_UUKar1":  { "UnicodeKey": "#$09C2", "Value": "e" },
            "A_UUKar2":  { "UnicodeKey": "#$09C2", "Value": "f" },
            "A_UUKar3":  { "UnicodeKey": "#$09C2", "Value": "g" },
            "A_RRIKar1": { "UnicodeKey": "#$09C3", "Value": "h" },
            "A_RRIKar2": { "UnicodeKey": "#$09C3", "Value": "i" },
            "A_AA":      { "UnicodeKey": "#$0986", "Value": "ab" }
        },
        "FullForms": {
            "A_K_K": { "Value": "J" },
            "A_H_M": { "Value": "Y" }
        },
        "SecondHalfForms": {
            "A_RFola_1": { "Value": "1" },
            "A_RFola_2": { "Value": "2" },
            "A_RFola_3": { "Value": "3" }
        }
    },
    "PreReplacements": [
        { "Key": "#$2018", "Value": "#{A_UKar1}#{A_UKar2}", "Comment": "macro pair" }
    ],
    "FullFormReplacements": [
        { "Key": "#$09A8#$09CD#$09A4", "Value": "Z", "Comment": "nta" }
    ],
    "PostReplacements": [
        { "Key": "#$0021", "Value": "#$00A1", "Comment": "bang" }
    ],
    "VowelRules": {
        "#$09C1": {
            "default": "#{A_UKar2}",
            "mappings": [
                { "consonants": "BaseLineLeft",  "value": "#{A_UKar1}", "process": "pre", "matchMode": 1 },
                { "consonants": "BaseLineRight", "value": "#{A_UKar2}", "process": "pre", "matchMode": 1 },
                { "consonants": "Conjunction",   "value": "#{A_UKar3}", "process": "pre", "matchMode": 0 },
                { "consonants": "RaPhalas1",     "value": "#{A_UKar3}", "process": "post", "matchMode": 1 }
            ]
        }
    },
    "RaPhalaGroups": {
        "RaPhalas1": [ "#{A_RFola_1}" ]
    },
    "GroupKarCorrections": [
        { "group": "RaPhalas1", "from": "#{A_UUKar1}", "to": "#{A_UUKar2}" }
    ],
    "ConsonantGroups": {
        "BaseLineLeft":  [ "#$0995", "#$0996" ],
        "BaseLineRight": [ "#$09A4", "#$0997" ],
        "Conjunction":   [ "#$0995#$09CD#$0995" ],
        "RfolaMyGroup":  [ "#$0997", "#$0996" ]
    },
    "RfolaRules": [
        { "consonants": "RfolaMyGroup", "value": "#{A_RFola_1}", "replaceLen": 2 }
    ],
    "KarCorrections": [
        { "char": "#{A_RR}", "from": "#{A_UUKar1}", "to": "#{A_UUKar2}", "Comment": "rra + uu-kar" }
    ]
}"##;

fn fixture() -> Mapping {
    Mapping::from_json(FIXTURE).expect("the fixture parses")
}

#[test]
fn every_section_of_the_fixture_is_parsed() {
    let mapping = fixture();
    assert_eq!(mapping.encoding, "ANSI schema test");
    // Constants: `#$` and `#{…}` are resolved while parsing.
    assert_eq!(mapping.glyph("A_UKar1"), "a");
    assert_eq!(mapping.glyph("A_K_K"), "J");
    assert_eq!(mapping.pre_replacements.len(), 1);
    assert_eq!(mapping.full_form_replacements.len(), 1);
    assert_eq!(mapping.vowel_rules.len(), 1);
    assert_eq!(mapping.vowel_rules[0].mappings.len(), 4);
    assert_eq!(mapping.ansi_groups["RaPhalas1"], vec!["1".to_owned()]);
    assert_eq!(mapping.consonant_groups["Conjunction"].len(), 1);
    assert_eq!(mapping.rfola_rules.len(), 1);
    assert_eq!(mapping.kar_corrections.len(), 1);
    assert_eq!(mapping.group_kar_corrections.len(), 1);
    assert_eq!(mapping.group_kar_corrections[0].group, "RaPhalas1");

    // GroupKarCorrections are expanded after PostReplacements, in the order
    // `FinalTouch` applies them: `member + from` then `from + member`.
    let post = &mapping.post_replacements;
    assert_eq!(post[0], ("!".to_owned(), "\u{a1}".to_owned()));
    assert_eq!(
        post[1..],
        [
            ("1e".to_owned(), "1f".to_owned()),
            ("e1".to_owned(), "f1".to_owned()),
        ]
    );
}

#[test]
fn phase_1_and_2_resolve_macros_and_pre_replacements() {
    // The pre pass runs on raw Unicode, before everything else, and expands
    // both `#{…}` references.
    assert_eq!(convert(&fixture(), "\u{2018}"), "ab");
    // A constant value with two code points still converts within the vowel
    // stage.
    assert_eq!(convert(&fixture(), "\u{986}"), "ab");
}

#[test]
fn phase_3_to_5_run_the_vowel_rules_by_consonant_group() {
    let mapping = fixture();
    // BaseLineLeft picks A_UKar1 (`a`), BaseLineRight picks A_UKar2 (`b`).
    assert_eq!(convert(&mapping, "\u{995}\u{9c1}"), "Ka");
    assert_eq!(convert(&mapping, "\u{9a4}\u{9c1}"), "Tb");
    // No group matches: the rule default (`A_UKar2`).
    assert_eq!(convert(&mapping, "\u{9ae}\u{9c1}"), "gb");
    // `matchMode: 0` matches the whole `Conjunction` cluster.
    assert_eq!(convert(&mapping, "\u{995}\u{9cd}\u{995}\u{9c1}"), "Jc");
}

#[test]
fn phase_4_rfola_and_phase_5_post_pass() {
    let mapping = fixture();
    // গ is in `RfolaMyGroup`, so `্র` becomes `A_RFola_1` (`1`). The u-kar keeps
    // its pre-pass form (`b`) until the post pass sees the r-phala glyph and
    // switches it to `RaPhalas1`'s form (`c`).
    assert_eq!(convert(&mapping, "\u{997}\u{9cd}\u{9b0}\u{9c1}"), "G1c");
}

#[test]
fn phase_6_full_forms_are_greedy_and_longest_first() {
    let mapping = fixture();
    // The document's own `FullFormReplacements` row.
    assert_eq!(convert(&mapping, "\u{9a8}\u{9cd}\u{9a4}"), "Z");
    // A derived full form, from the `A_K_K` / `A_H_M` constants.
    assert_eq!(convert(&mapping, "\u{9b9}\u{9cd}\u{9ae}"), "Y");
    assert_eq!(convert(&mapping, "\u{995}\u{9cd}\u{995}"), "J");
}

#[test]
fn phase_8_kar_corrections_and_group_kar_corrections() {
    let mapping = fixture();
    // `KarCorrections`: A_RR + A_UUKar1 becomes A_RR + A_UUKar2.
    assert_eq!(convert(&mapping, "\u{9dc}\u{9c2}"), "Qf");
    // `FinalTouch` swaps the r-phala glyph and the kar (`1e` → `e1`), then the
    // `GroupKarCorrections` expansion rewrites `e1` into `f1`.
    assert_eq!(convert(&mapping, "\u{996}\u{9cd}\u{9b0}\u{9c2}"), "Lf1");
    // `PostReplacements` run after the stages, on the finished bytes.
    assert_eq!(convert(&mapping, "!"), "\u{a1}");
}

/// The folders a local V1–V7 checkout may be in.
fn local_mapping_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("AVRO_ANSI_MAPPINGS") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("AVRO_ASSETS") {
        let root = PathBuf::from(dir);
        dirs.push(root.join("ansi_mappings"));
        dirs.push(root);
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ansi_mappings"));
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
    dirs
}

#[test]
fn the_shipped_documents_keep_every_section_alive() {
    // V1–V7 are external assets, so this stands down on a clone without them.
    // When they are present, every section they define must reach the typed
    // definition and the pipeline — none may end up as dead data.
    let files: Vec<PathBuf> = ["1", "2", "3", "4", "5", "6", "7"]
        .iter()
        .filter_map(|version| {
            local_mapping_dirs().into_iter().find_map(|dir| {
                std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .find(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| {
                                name.starts_with(&format!("V{version} ")) && name.ends_with(".json")
                            })
                    })
            })
        })
        .collect();
    if files.is_empty() {
        eprintln!("no local V1–V7 mapping files: standing down");
        return;
    }

    for path in &files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let definition =
            load_ansi_encoding_from_path(path).unwrap_or_else(|error| panic!("{name}: {error}"));
        let mapping = Mapping::from_json(&std::fs::read_to_string(path).expect("reads"))
            .unwrap_or_else(|error| panic!("{name}: {error}"));

        assert!(!definition.constants.is_empty(), "{name}: Constants");
        assert_eq!(
            definition.pre_replacements.len(),
            mapping.pre_replacements.len(),
            "{name}: PreReplacements"
        );
        assert_eq!(
            definition.full_form_replacements.len(),
            mapping.full_form_replacements.len(),
            "{name}: FullFormReplacements"
        );
        assert_eq!(
            definition.vowel_rules.len(),
            mapping.vowel_rules.len(),
            "{name}: VowelRules"
        );
        assert_eq!(
            definition.consonant_groups.len(),
            mapping.consonant_groups.len(),
            "{name}: ConsonantGroups"
        );
        assert_eq!(
            definition.raphala_groups.groups, mapping.ansi_groups,
            "{name}: RaPhalaGroups"
        );
        assert_eq!(
            definition.rfola_rules.len(),
            mapping.rfola_rules.len(),
            "{name}: RfolaRules"
        );
        assert_eq!(
            definition.kar_corrections.len(),
            mapping.kar_corrections.len(),
            "{name}: KarCorrections"
        );
        assert_eq!(
            definition.group_kar_corrections.len(),
            mapping.group_kar_corrections.len(),
            "{name}: GroupKarCorrections"
        );

        // A `GroupKarCorrections` row adds two post pairs per group member, so
        // the pipeline's list must be longer than the document's.
        let expanded: usize = mapping
            .group_kar_corrections
            .iter()
            .map(|row| 2 * mapping.ansi_groups.get(&row.group).map_or(0, Vec::len))
            .sum();
        assert_eq!(
            mapping.post_replacements.len(),
            definition.post_replacements.len() + expanded,
            "{name}: the group corrections were expanded"
        );

        // An r-phala with a u-kar exercises the consonant groups, the r-phala
        // rules, the vowel rules and the reordering at once. Whatever the file
        // maps them to, the answer is ANSI: no Bengali code point survives.
        let probe = definition.convert("\u{995}\u{9cd}\u{9b0}\u{9c1}");
        assert!(
            !probe.chars().any(|c| ('\u{980}'..='\u{9ff}').contains(&c)),
            "{name}: {probe:?} still holds a Bengali code point"
        );
        assert!(
            !definition
                .convert("\u{9b7}\u{9cd}\u{9a3}\u{9cd}\u{9a3}")
                .is_empty(),
            "{name}: a complex conjunct converts to something"
        );
    }
    assert_eq!(files.len(), 7, "every shipped ANSI version was checked");
}

#[test]
fn a_document_without_the_optional_sections_still_converts() {
    // Constants only: every optional section is untouched and the pipeline
    // stays at its compiled default.
    let mapping = Mapping::from_json(
        r##"{
            "Metadata": { "Encoding": "minimal" },
            "Constants": { "Consonants": { "A_K": { "UnicodeKey": "#$0995", "Value": "K" } } }
        }"##,
    )
    .expect("a minimal document parses");
    assert!(mapping.vowel_rules.is_empty());
    assert!(mapping.rfola_rules.is_empty());
    assert!(mapping.post_replacements.is_empty());
    assert!(mapping.group_kar_corrections.is_empty());
    assert_eq!(convert(&mapping, "\u{995}"), "K");

    // The typed layer agrees and reports no group corrections.
    let definition = load_encoding_from_json(FIXTURE).expect("the fixture parses");
    assert_eq!(definition.group_kar_corrections.len(), 1);
    assert_eq!(definition.group_kar_corrections[0].to, "f");
}
