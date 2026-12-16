# Phonetic corpus

Key scripts for `avrophonetic*`, the layout id that routes to `PhoneticEngine`
(`crates/avro-core/src/phonetic_engine.rs`, `docs/DECISIONS.md` R-D25).

These do not run in the parity job: there are no Delphi captures to compare
with. A unit test in `avro-cli` replays every one of them, so the directory is
executed by `cargo test` and cannot rot; `corpus run tests/corpus-phonetic`
still works by hand. The
the original Delphi oracle harness loads its own layout document and drives `TGenericLayoutModern` /
`TGenericLayoutOld`; the phonetic engine is `TE2BCharBased`, reached through the
main form and its preview window, and `AvroOracle.dpr` has no mode for it.

Every case therefore carries `"source": "hand"`, and under R-D5 a hand case
cannot close a row in `docs/PARITY.md`. What they buy is a pin: the grammar
table comes from `rupantor`, so a dependency bump, a stray state fixup in the
engine, or a change to the diff rule fails here instead of reaching a user.

Expectations were read from `clsE2BCharBased.pas` (`ProcessSpace`,
`ProcessEnter`, `DoBackspace`, `ParseAndSendNow`) and from the grammar; where
the two disagree, the case records what this build does and the mismatch is a
parity question, not a test bug.

A phonetic case names no layout fixture and needs none: the grammar
reads keys, not a key map, so its `style` field is recorded and ignored.

When `AvroOracle.exe` grows a phonetic mode, its captures can be imported into
`tests/corpus` as `"source": "delphi"` cases and these can retire.
