# Behaviour parity checklist

The ten behaviours of plan §5.2. The rule for this file: a behaviour moves off
`stubbed` only when the corpus (not an opinion) shows the Rust engine matching
the Delphi engine's edit stream for it — see `docs/DECISIONS.md` R-D5.

| # | Behaviour | Status | Corpus cases | Work package |
| --- | --- | --- | --- | --- |
| 1 | Consonant + hasanta + consonant (conjunct) | **done** | c000201, c000301 | 1.3 |
| 2 | Reph — visual reorder, logical append | stubbed | c000102 | 1.4 |
| 3 | Pre-base kars `ি ে ৈ` — buffered in old style, appended in Unicode | **done** (old + modern) | c000202, c000211, c000302, c000311, c000406, c000502 | 1.3 / 1.4 |
| 4 | Post-base kars `ী ু ূ ৃ` | **done** (old + modern, partial: unshifted ু ৃ) | c000601, c000602, c000603, c000604, c000701, c000702, c000703, c000704 | 1.3 |
| 5 | `ো` / `ৌ` split and recombine | **done** (both) | c000206, c000306, c000413, c000504, c000507 | 1.3 |
| 6 | ZWJ / ZWNJ (`ি` + ZWNJ, `্` + ZWNJ) | **done** (both; `্` + ZWNJ captured, `ি` + ZWNJ hand-only) | c000207, c000307 | 1.4 |
| 7 | Chandrabindu auto-fix | **done** (both) | c000205, c000305, c000411, c000505, c000508, c000515 | 1.4 |
| 8 | Toggle-on-backspace (old/ANSI only) | **done** (old Unicode kar cancel) | c000212 | 1.4 |
| 9 | Word boundary, space handling, punctuation commit | **done** (space, literal punctuation commit, reph-tail backspace; both) | c000208, c000308, c000405, c000409, c000414, c000503, c000510, c000511, c000512, c000513, c000516, c000605, c000606, c000607, c000608, c000705, c000706, c000707, c000708 | 1.3 |
| 10 | Dead keys and escape (`\\`) | stubbed | — (needs oracle) | 1.4 |

## Annotation

- **Corpus cases** names the cases that carry `source: delphi` and prove each
  behaviour. Hand-written scaffolding cases (`source: hand`) are not parity
  evidence; they remain until a delphi case covers the behaviour (R-D5).
- Behaviour 10 still has no delphi case on purpose: writing a
  plausible-looking expectation for it from memory would create a case that
  passes for the wrong reason. It waits for the oracle.
- Bengali digits and the full kar set (Appendix C) are engine data, not
  behaviour switches; c000009 pins only that digits pass through the engine
  path.
- WP 1.3 implemented the modern engine in `crates/avro-core/src/modern.rs`:
  conjuncts, hasanta rules, kars and chandrabindu order, reph, length mark,
  word boundaries, backspace units. WP 1.4 ported the old-style engine
  (`crates/avro-core/src/old.rs`) for Unicode: the kar run, pre-base buffering,
  the conjunct that takes a pending kar, the delimiter flush, backspace that
  pops one press, and the hasanta vowel-prefix rules.
- The Delphi oracle now covers both engines for space flush, word-start and
  reph-tail backspace, double-hasanta ZWNJ, chandrabindu reorder, the e-kar→e-kar
  commit, the hasanta→vowel precedence, the post-base kar on an already-typed
  consonant, the chandrabindu+hasanta+consonant ordering, the length-mark→OU-kar
  path, and the is-this-a-pending-kar question. The ANSI converter, the shifted
  post-base kars (`ী`, `ূ`, `ৄ`) and the shifted delimiters still have no oracle
  evidence.
- `corpus run` now drives `ModernEngine` / `OldEngine` on the shipped Jatiya
  fixture instead of `StubEngine`. That makes the hand cases executable, not
  observed: a row moves off `stubbed` only on the strength of the `source:
  delphi` cases listed above (R-D5).
- c000102 types `v g j`, the natural logical reph sequence; the Jatiya fixture
  has no single reph key, so this case does not exercise the separate
  "reph moves in front of the consonant" path (the unit test does). c000105
  covers `্` + ZWNJ only; ZWJ and the other Shift-dependent variants stay out
  of capture for the reason in `oracle/README.md` ("Limits of what this can
  capture").

### Completed in this round (post-base kar + literal-delimiter capture block)

Captured from the Delphi engine with `oracle/AvroOracle.exe` on the shipped
`tests/fixtures/national-jatiya.avrolayout`, unshifted only:

- **Post-base kar (row 4):** `কু` (j,s), `ক্ + উ` (j,g,s → hasanta replaced by উ),
  `কৃ` (j,a), `ক্ + ঋ` (j,g,a → hasanta replaced by ঋ), both engines.
  Case ids c000601–c000604 (old), c000701–c000704 (modern). All eight cases
  import cleanly and pass `corpus run --compare delphi`.
  Note: `ী` and `ূ` need Shift and are not capturable headless; they stay
  hand-sourced. The captured cases are `ু` and `ৃ` (both unshifted); `ৄ` is
  shift+e in Jatiya and not captured here.
- **Literal delimiter commit (row 9 sub-case):** comma and minus typed after a
  consonant (j,comma; j,minus) and after a consonant cluster (j,g,k,comma;
  j,g,k,minus), both engines. Each capture shows the pending word flushed as
  literal text and then the punctuation inserted as its own edit, so the
  delimiter path now has evidence beyond space. Case ids c000605–c000608 (old),
  c000705–c000708 (modern).
  Shifted delimiters are still out (see below).

## Sample-corpus caveat

Most cases in `tests/corpus/` today are derived from this plan, not from a
Delphi build. The final text is self-consistent with the edit stream in each
case (the runner replays the edits), but the *edits themselves* are
expectations, not observations — except where the row above says **done**.
Do not quote a green `corpus run` as evidence of parity for a `stubbed`
behaviour; the rule is R-D5.

### Still open

- Row 2 (single-key reph) remains stubbed: Jatiya has no standalone reph key;
  reph = র + ্ (v + g).
- Row 10 (dead keys / escape) remains stubbed: needs oracle cases.
- Shifted post-base kar (`ী`, `ূ`, `ৄ`) and shifted delimiter cases stay
  hand-sourced until a harness can hold Shift.
