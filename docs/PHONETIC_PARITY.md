# Phonetic parity audit

Date: 2026-12-09

## Baseline

The typing engine is the old Avro keyboard's `clsEnglishToBangla.pas`, not
`clsPhoneticRegExBuilder.pas`. The latter only builds spell-checker regexes;
for example it would map `aa` to `আ`, while the typing engine produces `আআ`.

The oracle was a small Delphi program linked against the official unit. It
wrote one output row per input row, with the id preserved, so the comparison
is positional rather than dependent on text parsing.

## Corpus and result

Input: every lowercase ASCII sequence of length 1, 2 and 3 (18,278 rows).
Output: the official engine's exact string for each row.

| Class | Rows |
| --- | ---: |
| Exact match | 17,519 |
| Intentional project/Borno deviation | 754 |
| Known residual engine difference | 5 |
| **Total** | **18,278** |

Agreement outside the intentional deviations is 18,273 / 18,278 (99.97%).
The 754 intentional rows are 703 inputs starting with `y` and 51 inputs
containing `xx`.

## Intentional deviations

- Initial `y`: the project keeps its established canonical initial-ya rule
  (`y` -> `য়`). The old engine produces `ইয়`. This predates the Borno work
  and is covered by the existing canonical-ya tests.
- `xx`: BornoTSF's chandrabindu token (`ঁ`). The official engine has no such
  token and would transliterate the two keys as `এক্সক্স`.
- The other Borno tokens are outside this lowercase-letter corpus.

The `km` rule is not excluded: it now matches the official engine for the
whole corpus, including `kma`, `kmk`, `kmr`, `kmb`, `kkm`, `lkm`, `nkm` and
`skm`. The official engine emits a fixed `ক্ম` and then parses the next key;
the implementation keeps the `m` in the ordinary stream, removes the
converter's hasanta after `ম` when the next consonant must stay independent,
and keeps it for the phala forms (`r`, `w`, `y`, `z`).

## Known residual differences

These five rows are pre-existing `rupantor`/old-engine differences and are
not caused by the new Borno tokens. They are left visible rather than
silently patched in the scanner:

| Input | Official | Project | Cause |
| --- | --- | --- | --- |
| `psh` | `প্সহ` | `পশ` | `rupantor` has an explicit `psh` macro |
| `rrr` | `ররর` | `র্র` | different reph handling for repeated `r` |
| `rry` | র + hasanta + ZWJ + hasanta + য | র + র + ZWJ + hasanta + য | different reph/ZWJ handling |
| `wrr` | `ওরর` | `ও্রর` | different reph handling |
| `xrr` | `এক্সরর` | `এক্স্রর` | different reph handling |

Fixing these would require changing the shared grammar or adding
context-sensitive exceptions wider than the Borno overlay. They are recorded
so a future parity pass can decide deliberately.

## Borno behaviours covered here

- Literal escaping follows BornoTSF's split at the first backslash run. A
  single backslash translates the left side and keeps one literal backslash;
  a double backslash leaves the left side raw and drops both; a longer run of
  `k` keeps `floor(k / 2)` backslashes and translates the left side for even
  `k >= 4`, leaving it raw for odd `k >= 3`.
- The `t` key followed by two backticks -> `ৎ`; with a following `a` the
  vowel stays independent (`ৎআ`).
- `TH` and `X` -> `ৎ`; `xx` -> `ঁ`; `./` -> nukta; two backticks -> a literal
  backtick.
- `km` -> `ক্ম`, with context handled as described above.

The existing `,,`, `,.` and `,..` behaviour is unchanged. `,,` still emits a
plain hasanta (Borno), while the official engine uses hasanta plus ZWNJ.

## TSF boundary

`is_punctuation` no longer claims the backtick (`0xC0`) or backslash (`0xDC`).
Both keys now reach the phonetic engine and stay in the composition.

An unshifted period opens `PendingPunctuation::Dot`. If the next key is an
unshifted slash, the engine receives `./` and the composition ends after the
nukta. Any other next key uses the existing pending-word flow. This is
covered by unit tests in `avro-tsf`; it has not been exercised on a live TSF
host in this environment.

Dead-key keyboard layouts can still reserve the backtick or backslash key
before TSF sees a character. The change fixes layouts whose key produces a
character, such as the standard US layout.

## Reproducing

1. Build the Delphi oracle from the official
   `Keyboard and Spell checker/Classes/clsEnglishToBangla.pas`.
2. Feed the 18,278 lowercase 1-3 sequences with ids.
3. Run `translate` over the same ids and compare strings.
4. Exclude the documented `y` and `xx` categories and check that only the
   five residual rows remain.

Repository tests: `cargo test -p avro-phonetic -p avro-tsf`.
