# Test fixtures

## `national-jatiya.avrolayout`

The `National (Jatiya)` layout Avro ships, used by
`crates/avro-core/tests/jatiya_end_to_end.rs` to run the real reader and the real
engine against a real key map. `corpus run` reaches it through the corpus id
`avro-jatiyo`; the alias lives in `crates/avro-cli/src/corpus.rs` because the
file is named after the layout, not the shorter corpus id.

**Provenance.** `assets/keyboard-layouts/National (Jatiya).avrolayout` from the
Avro source tree, which is MPL-2.0 (see `LICENSE`). The file is otherwise
byte-identical: same header, same 188 `Key_*` entries, same 15 numpad entries,
same order.

**What was removed.** The contents of the two embedded preview images
(`ImageNormalShift`, `ImageAltGrShift`) — about 2.1 MB of base64 that the reader
skips and that no test reads. Their elements remain, empty, so the document
still has the shape the reader expects.

**Why not the whole file.** A 2.1 MB fixture would be carried by every clone and
every CI job for twenty kilobytes of meaning. If a test ever needs the images
themselves, copy the file whole instead of editing this one.

**Not an oracle.** The expectations in the end-to-end test are derived from the
ported rules, not captured from the Delphi build; they prove the loader and the
engine agree with each other, not that either matches Avro (R-D5).

## `bornona.avrolayout`

The `Bornona` layout, added for one reason: its `Shift+F` is the single
character `র্`, so it is the only shipped layout in reach that exercises the
reph's move-in-front branch (`docs/PARITY.md` row 2). The corpus files
`bornona.old.unicode.jsonl` and `bornona.modern.unicode.jsonl` are captured from
the Delphi build on it.

**Provenance.** `assets/keyboard-layouts/Bornona.avrolayout` from the Avro source
tree, which is MPL-2.0 (see `LICENSE`).

**What was removed.** The contents of `ImageNormalShift` (about 1 MB of base64
that the reader skips), the same treatment as the Jatiya fixture; the element
stays, empty.
