# Test fixtures

## The seven shipped layouts

The `tests/fixtures/*.layout.json` files are the seven fixed keyboard layouts the
Avro build shipped, in the JSON schema of `docs/DECISIONS.md` R-D29. They are
the only layout documents the workspace reads: the retired Delphi XML format
has no parser, no reader and no file here.

| Fixture | Layout name | Corpus cases |
| --- | --- | --- |
| `avro-easy.layout.json` | Avro Easy | `avro-easy.*.unicode.jsonl` |
| `bijoy-layout.layout.json` | Bijoy Layout | `bijoy-layout.*.unicode.jsonl` |
| `bornona.layout.json` | Bornona | `bornona.*.unicode.jsonl` |
| `kyo-arabic.layout.json` | Kyo Arabic Easy (Arabic Phonetic) | `kyo-arabic.*.unicode.jsonl` |
| `munir-optima.layout.json` | Munir Optima (uni) | `munir-optima.*.unicode.jsonl` |
| `national-jatiya.layout.json` | National (Jatiya) | `avro-jatiyo.*.unicode.jsonl` |
| `probhat.layout.json` | Probhat | `probhat.*.unicode.jsonl` |

**Provenance.** The key tables were converted, slot for slot, from the
MPL-2.0 files in the Avro source tree (see `LICENSE`). The conversion preserved
every `Key_*` and `Num*` entry, including the empty ones and the ZWNJ/ZWJ
characters; `crates/avro-layout`'s fixture test and
`crates/avro-core/tests/shipped_layouts.rs` both hold the seven files to 203 keys
each.

**What is not here.** The two embedded preview images the old XML carried were
never read by the engine. They are gone with the XML format, and no fixture
contains a bitmap.

**Why a fixture and not the whole source file.** The JSON documents are the data
the engine actually uses, without CDATA, HTML entities, or a base64 payload that
no test reads.

**Not an oracle.** The expectations in the end-to-end tests are derived from the
ported rules, not captured from the Delphi build; they prove the loader and the
engine agree with each other, not that either matches Avro (R-D5).
