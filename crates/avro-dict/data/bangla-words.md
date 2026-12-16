# `bangla-words.tsv`

The extra Bengali word list `avro-dict` searches beside the shipped one.

## Format

Three columns, tab separated, one word per line:

```
<key>	<word>	<weight>
```

- `key` — the roman search key, lower case, with every `h` removed. The
  exporter's phonetic map spells `স্বাধীনতা` as `sadhinota` and `to_phonetic`
  spells it as `swadhinta`; `shadhinota` typed in Avro Phonetic reaches the row
  only when both sides drop the `h` of `sh`, `bh`, `th` and `kh`.
- `word` — the Bengali word. Only Bengali script, two to thirty-two characters.
- `weight` — how common the exporter ranked the word; higher comes first.
  `0` means unranked, `600` is the most common word in the export.

The file is sorted by `key`, so a prefix lookup is one binary search.

## Where it came from

The user exported the Bangla dictionaries of another keyboard as text and asked
for their words in the Avro Phonetic suggestion list. The rows merge:

- that keyboard's phonetic map (key → Bengali word),
- its non-phonetic word list, keyed here with `dhoni::convert_to_phonetic`,
- both ranked lists, as the weights,
- the learned extra words both dictionaries carry.

The English and sentence-history exports are not used: this list answers
Bengali suggestions only.

A third, historical source was the Avro Phonetic autocorrect database of the
Delphi build. Its 41,706 usable rows, mostly inflected verb forms
(`পুঁছেছিলেন`, `জ্বলছিলাম`), were merged into this list before the legacy format
was retired. The list is now shipped data: no code in this repository reads that
database, and no SQLite dependency exists. The rules that kept the merge clean
still describe the provenance of the rows:

- only words with three or more characters — the database also held single
  letters and loose clusters (`ভঁ`, `ভআ`), which are not words;
- only Bengali script (plus ZWNJ and ZWJ);
- no word the list already had, so the weights of the first two sources stayed;
- no key shorter than three letters, because the `h`-less key of a loose
  cluster can be one letter and would jump to the head of that prefix group;
- the row had to be reachable by a real Avro spelling (see below).

## The reachability test

A row is useful only if a typist can reach it. The key holds the letters without
`h` and in lower case, so the spelling a typist writes is that key with the `h`
of `sh`, `bh`, `th`, `kh` and of `হ` put back, and with `T`, `Th`, `D`, `Dh`,
`N`, `S`, `R` in upper case. A search over exactly those spellings asks
`avro_phonetic::translate` for each one; the row passes when one of them gives
the word and `avro_dict::suggest` lists the word for that spelling.

Of the 41,706 rows from the database, 21,972 pass the test as they came.

## The rows whose key was wrong

The other 19,734 rows are real words, but the exporter's key leaves out the
inherent `o` a typist must write: `আবদ্ধতা` sat under `abddta`, while the
spelling that produces it is `aboddhta` (`o` after `ব`, `ddh` for `দ্ধ`). For
those rows the key itself was replaced: the same search now runs without the
old key, and the spelling it finds becomes the row's key, stored in the same
form (lower case, without `h`), so `aboddhta` is stored as `aboddta`.

9,118 rows were given a new key this way and are back; every one of them was
checked again and a normal spelling of the new key reaches it.

The search knows the reph and the conjunct too. A reph (`র্`) is typed as a
double `r` or as `r` and a hasanta (`কর্ম` is `korrmo` or `kor,,mo`), and the
hasanta of a conjunct may be written out (`ক্ক` is `kk` or `k,,k`). With those
rules 379 more rows came back — `আবর্তযুক্ত` as `abor,,tzukt` — and every one of
them passes the same check. 10,237 words still have no spelling and stay out.
The table holds 263,500 rows.

Two files in the same folder, `autodict.dct` and `autodict-1.dct`, are Avro's
emoji autocorrect tables: an emoticon and the emoji it gives. Both sides are
not Bengali, so none of their lines are words and none are taken.

## Rebuilding

The list is shipped as data; there is no rebuild script. The one that added the
legacy database rows was removed together with the Delphi format: a fresh build
must not need the Delphi database, a SQLite connection, or a file outside this
repository. `crates/avro-core/examples/word_list_tool.rs` remains for checking
the shipped list, but it reads `crates/avro-dict/data/bangla-words.tsv`.
