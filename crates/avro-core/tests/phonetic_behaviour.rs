//! Integrated phonetic behaviour for the Avro Keyboard  `km`
//! rule, exercised through the public [`PhoneticEngine`] key path.

use avro_core::{Engine, KeyEvent, PhoneticEngine};

fn typed(input: &str) -> String {
    let mut engine = PhoneticEngine::default();
    for ch in input.chars() {
        engine.key(KeyEvent::text(ch));
    }
    engine.preview()
}

#[test]
fn every_requested_phonetic_behaviour_passes_through_the_engine() {
    let cases: &[(&str, &str)] = &[
        ("kotha", "কথা"),
        ("t``", "ৎ"),
        ("t``a", "ৎআ"),
        ("THa", "ৎআ"),
        ("Xa", "ৎআ"),
        ("xxa", "ঁআ"),
        ("k`t", "কত"),
        ("k./", "ক\u{09BC}"),
        ("k./a", "ক\u{09BC}আ"),
        ("./", "\u{09BC}"),
        ("``", "`"),
        ("t```", "ৎ"),
        ("t````", "ৎ`"),
        (r"facebook\\-er", "facebook-এর"),
        (r"a\b", "আ\\ব"),
        (r"a\\b", "aব"),
        (r"a\\\b", "a\\ব"),
        (r"a\\\\b", "আ\\\\ব"),
        (r"a\\\\\b", "a\\\\ব"),
        (r"a\\\\\\b", "আ\\\\\\ব"),
        ("km", "ক্ম"),
        ("kma", "ক্মা"),
        ("kmk", "ক্মক"),
        ("kmr", "ক্ম্র"),
        ("kmb", "ক্মব"),
        ("kmw", "ক্ম্ব"),
        ("kmT", "ক্মট"),
        ("kkm", "ক্কম"),
        ("lkm", "ল্কম"),
        ("nkm", "ঙ্কম"),
        ("skm", "স্কম"),
        ("k,,k", "ক\u{09CD}\u{0995}"),
        ("k,.k", "ক\u{09CD}\u{200C}\u{0995}"),
        ("k,..k", "ক\u{09CD}\u{200D}\u{0995}"),
        ("::", "ঃঃ"),
        ("::`", "ঃ:"),
        ("aa", "আআ"),
    ];
    for &(input, want) in cases {
        assert_eq!(typed(input), want, "input {input:?}");
    }
}
