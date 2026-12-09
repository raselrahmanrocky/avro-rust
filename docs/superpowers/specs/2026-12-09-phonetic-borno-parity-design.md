# Phonetic parity: official Avro plus BornoTSF features

Date: 2026-12-09
Status: implemented; awaiting the full repository gate and user review

## Context

The Windows rewrite translates phonetic keys through `avro-phonetic`, which wraps
`rupantor` 0.3.0. Several behaviours the user expects are missing:

- The `t` key followed by two backticks should become `ৎ`, but the TSF boundary
  commits the composition before the phonetic engine sees the backtick.
- The backtick accent key cannot prevent a conjunct, because it is classified as
  punctuation by the TSF layer.
- BornoTSF supports literal backslash escaping and several symbol/diacritic
  tokens that the Avro rule table does not have.
- The official typing engine has an active `km` rule (`ক্ম`) that `rupantor` lacks.

The user asked for all of these, chose the official typing engine as the parity
baseline, and asked for the Borno features to behave like BornoTSF.

## Audit target

The typing engine is `clsEnglishToBangla.pas`. `clsPhoneticRegExBuilder.pas` is
the spell-checker's regex builder, not the typing engine: for example it has an
`aa` rule, while the official keyboard produces `আআ` for `aa`. The audit therefore
uses `clsEnglishToBangla.pas` and a Delphi oracle built from it.

The audit identified `km` as the main active rule gap. `chh` and `Gb` exist only
as commented-out rules in the old engine and are not required. Five residual
differences (`psh`, `rrr`, `rry`, `wrr`, `xrr`) are pre-existing `rupantor`
behaviour outside the Borno overlay and are recorded in `docs/PHONETIC_PARITY.md`.

## Goals

1. Match the official typing engine for ordinary phonetic input, including `km`.
2. Add BornoTSF's literal escaping and the requested Borno token mappings.
3. Let the TSF layer pass backtick, backslash and the `./` sequence to the engine.
4. Keep the change testable without a live Windows host where possible.

## Non-goals

- Do not import the spell-checker regex-builder patterns.
- Do not replace `rupantor` with a fork or a second grammar.
- Do not change the existing Borno `,,`, `,.`, `,..` or colon-run behaviour.
- Do not add Borno's `::` -> `ঃ` rule; the existing Avro `::` -> `ঃঃ` stays.
- Do not import the full Borno conjunct table; only the missing official `km` rule.

## Literal escaping

Escaping is implemented before tokenization, following BornoTSF's `parse` split at
the first backslash run. Let `k` be the length of that run, `left` the text before
it, and `right` the text after it.

| run | right non-empty | right empty |
| --- | --- | --- |
| 1 | `translate(left) + "\\" + translate(right)` | `translate(left) + "\\"` |
| 2 | `left + translate(right)` | `left` |
| 3 | `left + "\\" + translate(right)` | `left + "\\"` |
| 4 | `translate(left) + "\\\\" + translate(right)` | `translate(left) + "\\\\"` |
| >4 odd | `left + "\\" * ((k-1)/2) + translate(right)` | `left + "\\" * ((k-1)/2)` |
| >4 even | `translate(left) + "\\" * (k/2) + translate(right)` | `translate(left) + "\\" * (k/2)` |

The raw `left` side is not transliterated. The top-level non-ASCII guard stays: a
mixed Bengali/ASCII string is returned unchanged, because `rupantor` panics on
multi-byte input.

## Borno token overlay

The overlay scanner matches the longest token at each position and flushes the
pending ordinary segment before emitting a fixed result.

| token | result | notes |
| --- | --- | --- |
| `t` + two backticks | `ৎ` | checked before the generic double-backtick |
| `TH` | `ৎ` | uppercase only |
| `X` | `ৎ` | uppercase only |
| `xx` | `ঁ` | lowercase only |
| `./` | `়` | nukta |
| two backticks | literal backtick | generic pair, not when part of the `t` token |
| `km` | `ক` + hasanta | consumes only `k`; `m` is parsed with official context |

The `t` + two-backtick token is emitted directly rather than left to
`rupantor`. That keeps the following vowel independent: `t` + two backticks +
`a` becomes `ৎআ`, matching both the official engine and Borno. For `km`, the trailing `m` stays in
the ordinary stream so a following vowel becomes a dependent sign (`kma` ->
`ক্মা`). The ordinary conversion supplies the `ম`; its hasanta is removed when
the next consonant must stay independent and kept for the phala forms.

The generic double-backtick token emits a literal backtick and resets the
hasanta state. A single backtick remains ordinary input and keeps its existing
`rupantor` bypass semantics.

## TSF boundary changes

- Remove `0xC0` (backtick) and `0xDC` (backslash) from `is_punctuation`.
- Keep `wants_key` claiming both virtual keys.
- Add `PendingPunctuation::Dot` for an unshifted period. The period is sent to the
  engine and stays in the composition, so the danda is visible immediately.
- If the next key is `/`, transition to `Complete(None)`: the engine receives
  `./` and emits the nukta, then the composition ends.
- Any other next key falls through to the existing behaviour. An ordinary key
  finishes the current grammar word and starts a new one in the same visible
  composition; punctuation commits the composition as before.
- Reconstruct `Dot` from a key buffer ending in `.` when backspace removes a key.

Dead-key layouts that produce no character for `0xC0` or `0xDC` still leave those
keys to the keyboard. The fix is for layouts where they produce a character, such
as the standard US layout.

## Testing

- `avro-phonetic` unit tests cover the escaping table, the `t` + two-backtick
  token, `TH`, `X`, `xx`, `./`, the literal double backtick, `km`, `kma`, and the
  existing comma/colon behaviour.
- `avro-tsf` key tests cover the punctuation classification and the `Dot`
  transition to `./`.
- A Delphi oracle built from `clsEnglishToBangla.pas` compares all 1-3 letter
  lowercase sequences (18,278 inputs) against `translate`: 17,519 exact matches,
  754 intentional `y`/`xx` deviations and 5 documented residual differences.
- The repository gate is: `cargo fmt --all -- --check`, `cargo clippy --workspace
  --all-targets -- -D warnings`, `cargo test --workspace`, the fixed-layout corpus
  comparison (1713/1713), `cargo deny check` and `cargo audit`.

## Documentation

`docs/PHONETIC_PARITY.md` records the audit method, the result and the intentional
Borno deviations. This spec is the design record.

## Risks

- The pending period keeps the composition open for one key. The normal visible
  danda is unchanged, but a host that behaves unusually between the period and the
  next key could expose the open composition.
- Borno overrides deliberately diverge from official Avro for `TH`, `X`, `xx`,
  `./`, double backtick and escaping. Those are documented, not accidental.
- On true dead-key layouts, backtick and backslash may still belong to the
  keyboard.

## Commit policy

No commit is made without the user's explicit permission.
