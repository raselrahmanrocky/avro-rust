# Behaviour parity checklist

The ten behaviours of plan §5.2. The rule for this file: a behaviour moves off
`stubbed` only when the corpus (not an opinion) shows the Rust engine matching
the Delphi engine's edit stream for it — see `docs/DECISIONS.md` R-D5.

| # | Behaviour | Status | Corpus cases | Work package |
| --- | --- | --- | --- | --- |
| 1 | Consonant + hasanta + consonant (conjunct) | **done** | c000201, c000301 | 1.3 |
| 2 | Reph — visual reorder, logical append | stubbed | c000102 | 1.4 |
| 3 | Pre-base kars `ি ে ৈ` — buffered in old style, appended in Unicode | **done** (old + modern) | c000202, c000211, c000302, c000311, c000406, c000502 | 1.3 / 1.4 |
| 4 | Post-base kars `ী ু ূ ৃ` | stubbed | — (needs oracle) | 1.3 |
| 5 | `ো` / `ৌ` split and recombine | **done** (both) | c000206, c000306, c000504 | 1.3 |
| 6 | ZWJ / ZWNJ (`ি` + ZWNJ, `্` + ZWNJ) | **done** (both) | c000207, c000307, c000409, c000413, c000505, c000508, c000511 | 1.4 |
| 7 | Chandrabindu auto-fix | **done** (both) | c000205, c000305, c000411, c000508, c000515 | 1.4 |
| 8 | Toggle-on-backspace (old/ANSI only) | **done** (old Unicode kar cancel) | c000212 | 1.4 |
| 9 | Word boundary, space handling, punctuation commit | **done** (space + reph-tail backspace, both) | c000208, c000308, c000405, c000414, c000503, c000507, c000510, c000512, c000513, c000516 | 1.3 |
| 10 | Dead keys and escape (`\\`) | stubbed | — (needs oracle) | 1.4 |

## Annotation

- **Corpus cases** names the cases that carry `source: delphi` and prove each
  behaviour. Hand-written scaffolding cases (`source: hand`) are not parity
  evidence; they remain until a delphi case covers the behaviour (R-D5).
- Behaviours 4 and 10 still have no delphi case on purpose: writing a
  plausible-looking expectation for them from memory would create a case that
  passes for the wrong reason. They wait for the oracle.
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
  path, and the is-this-a-pending-kar question. The ANSI converter and post-base
  kars still have no oracle evidence.
- `corpus run` now drives `ModernEngine` / `OldEngine` on the shipped Jatiya
  fixture instead of `StubEngine`. That makes the hand cases executable, not
  observed: every row above remains `stubbed` until a `source: delphi` case
  exists (R-D5).
- c000102 types `v g j`, the natural logical reph sequence; the Jatiya fixture
  has no single reph key, so this case does not exercise the separate
  "reph moves in front of the consonant" path (the unit test does). c000105
  covers `্` + ZWNJ only; ZWJ and the other Shift-dependent variants stay out
  of capture for the reason in `oracle/README.md` ("Limits of what this can
  capture").

## Sample-corpus caveat

Most cases in `tests/corpus/` today are derived from this plan, not from a
Delphi build. The final text is self-consistent with the edit stream in each
case (the runner replays the edits), but the *edits themselves* are
expectations, not observations — except where the row above says **done**.
Do not quote a green `corpus run` as evidence of parity for a `stubbed`
behaviour; the rule is R-D5.
