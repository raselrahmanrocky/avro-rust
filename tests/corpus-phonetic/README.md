# Phonetic corpus — outside the runnable gate

These are the Phase 0 hand-written cases for the phonetic engine
(`avrophonetic*`). They are kept here, unchanged, because their expectations are
still the plan's description of the phonetic grammar.

They are **not** in `tests/corpus`: `corpus run` now drives the real fixed-layout
engines (`ModernEngine` / `OldEngine`) and there is no phonetic engine to run
them against yet (`crates/avro-phonetic` is still a stub). Running this directory
is expected to fail with "no `.avrolayout` fixture", which is the honest answer:
a fixed layout is not a substitute for the phonetic grammar.

`corpus validate tests/corpus-phonetic` still accepts the files structurally.
When the phonetic engine lands, its cases come back into the gate with the same
`source` rules as every other case — `hand` until the Delphi harness produces
`delphi` evidence.
