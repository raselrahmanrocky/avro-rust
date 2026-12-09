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
