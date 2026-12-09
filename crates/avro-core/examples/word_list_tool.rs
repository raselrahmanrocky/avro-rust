//! The word-list tool `crates/avro-dict/scripts/build-words.py` drives.
//!
//!   word_list_tool keys <words.txt>       one word per line → `key word 0`
//!   word_list_tool check <rows.tsv>       `path key word` for every row
//!   word_list_tool verify <rows.tsv>      same, but `avro_dict::suggest` must
//!                                         list the word (the row is in the list)
//!
//! `keys` makes the roman search key with `avro_dict::to_phonetic`, the same
//! call the table was built with.
//!
//! `check` asks whether a typist reaches the row. A key holds the letters
//! without `h` and in lower case, so a typist writes the key with the `h` of
//! `sh`, `bh`, `th`, `kh` and of `হ` back, and with `T`, `Th`, `D`, `Dh`, `N`,
//! `S`, `R` in upper case. The row passes when one such spelling translates to
//! the word. A row that fails is a real word with a wrong key when a spelling
//! that also writes the inherent `o` and the chandrabindu `^` translates to the
//! word; the stored form of that spelling becomes the row's key (`rekeyed`).
//! A row with no spelling at all is `failed`.

/// The letters a typist may write with a following `h`.
const ASPIRATE: &[char] = &['s', 'b', 't', 'k', 'c', 'd', 'g', 'j', 'p', 'f'];

/// The letters Avro writes in upper case for the retroflex sound.
const RETROFLEX: &[char] = &['t', 'd', 'n', 's', 'r'];

/// The Bengali letters that carry a sound, without the signs that ride on them.
fn base_letters(text: &str) -> Vec<char> {
    text.chars()
        .filter(|ch| match ch {
            '\u{0985}'..='\u{09B9}' => !matches!(
                *ch,
                '\u{0981}'..='\u{0983}' | '\u{09BC}'..='\u{09C4}' | '\u{09C7}'..='\u{09CE}'
            ),
            _ => false,
        })
        .collect()
}

/// The stored form of a spelling: what `avro_dict::search_key` compares.
fn stored_key(spelling: &str) -> String {
    spelling
        .to_lowercase()
        .chars()
        .filter(|ch| *ch != 'h')
        .collect()
}

fn is_prefix(small: &[char], big: &[char]) -> bool {
    big.starts_with(small)
}

/// A spelling search over the letters of a key.
struct Search<'a> {
    chars: &'a [char],
    word: &'a str,
    base: &'a [char],
    built: String,
    leaves: usize,
    /// Add the inherent `o` and the chandrabindu; off for a row whose key is
    /// already right, because an `o` would change the key.
    loose: bool,
}

impl Search<'_> {
    fn walk(&mut self, at: usize) -> Option<String> {
        if self.leaves >= 5_000 {
            return None;
        }
        if at == self.chars.len() {
            self.leaves += 1;
            return (avro_phonetic::translate(&self.built) == self.word)
                .then(|| self.built.clone());
        }

        let ch = self.chars[at];
        let mut options = vec![ch.to_string()];
        if ASPIRATE.contains(&ch) {
            options.push(format!("{ch}h"));
        }
        // The `h` of `হ` is dropped too, and it starts the syllable.
        options.push(format!("h{ch}"));
        if self.loose {
            options.push(format!("{ch}o"));
            if matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u') {
                options.push(format!("{ch}^"));
            }
            options.push(format!("{ch}ng"));
            // A reph (র্) is typed as a double `r` or as `r` and a hasanta.
            if ch == 'r' {
                options.push("rr".to_owned());
                options.push("r,,".to_owned());
            }
            // The hasanta of a conjunct is usually left out (`kk` is ক্ক),
            // but a typist may write it (`k,,k`).
            if !matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u')
                && self
                    .chars
                    .get(at + 1)
                    .is_some_and(|next| !matches!(next, 'a' | 'e' | 'i' | 'o' | 'u'))
            {
                options.push(format!("{ch},,"));
            }
        }
        if RETROFLEX.contains(&ch) {
            options.push(ch.to_ascii_uppercase().to_string());
            options.push(format!("{}h", ch.to_ascii_uppercase()));
        }

        for option in options {
            let before = self.built.len();
            self.built.push_str(&option);
            let letters = base_letters(&avro_phonetic::translate(&self.built));
            if is_prefix(&letters, self.base)
                && let Some(found) = self.walk(at + 1)
            {
                return Some(found);
            }
            self.built.truncate(before);
        }
        None
    }
}

fn spellings(key: &str, word: &str, loose: bool) -> Option<String> {
    let chars: Vec<char> = key.chars().collect();
    let base = base_letters(word);
    let mut search = Search {
        chars: &chars,
        word,
        base: &base,
        built: String::new(),
        leaves: 0,
        loose,
    };
    search.walk(0)
}

fn lines(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .expect("the input file is readable")
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    let input = args.get(1).cloned().unwrap_or_default();

    match mode {
        "keys" => {
            for word in lines(&input) {
                println!("{}\t{word}\t0", stored_key(&avro_dict::to_phonetic(&word)));
            }
        }
        "check" => {
            // The row is not in the list yet, so only the spelling itself can
            // be judged here; `verify` asks the finished table afterwards.
            for line in lines(&input) {
                let mut parts = line.split('\t');
                let (Some(key), Some(word)) = (parts.next(), parts.next()) else {
                    continue;
                };
                if spellings(key, word, false).is_some() {
                    println!("as-is\t{key}\t{word}");
                } else if let Some(spelling) = spellings(key, word, true) {
                    println!("rekeyed\t{}\t{word}", stored_key(&spelling));
                } else {
                    println!("failed\t{key}\t{word}");
                }
            }
        }
        "verify" => {
            // The row is in the list; typing its key must give the word.
            for line in lines(&input) {
                let mut parts = line.split('\t');
                let (Some(key), Some(word)) = (parts.next(), parts.next()) else {
                    continue;
                };
                match spellings(key, word, false) {
                    Some(spelling)
                        if avro_dict::suggest(&spelling)
                            .iter()
                            .any(|found| found == word) =>
                    {
                        println!("as-is\t{key}\t{word}")
                    }
                    _ => println!("missed\t{key}\t{word}"),
                }
            }
        }
        _ => {
            eprintln!("usage: word_list_tool keys|check|verify <file>");
            std::process::exit(2);
        }
    }
}
