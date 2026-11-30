# Behaviour parity checklist

The ten behaviours of plan §5.2. The rule for this file: a behaviour moves off
`stubbed` only when the corpus (not an opinion) shows the Rust engine matching
the Delphi engine's edit stream for it — see `docs/DECISIONS.md` R-D5.

| # | Behaviour | Status | Corpus cases | Work package |
| --- | --- | --- | --- | --- |
| 1 | Consonant + hasanta + consonant (conjunct) | stubbed | c000101 | 1.3 |
| 2 | Reph — visual reorder, logical append | stubbed | c000102 | 1.4 |
| 3 | Pre-base kars `ি ে ৈ` — buffered in old style, appended in Unicode | stubbed | c000103, c000107 | 1.3 / 1.4 |
| 4 | Post-base kars `ী ু ূ ৃ` | stubbed | — (needs oracle) | 1.3 |
| 5 | `ো` / `ৌ` split and recombine | stubbed | c000104 | 1.3 |
| 6 | ZWJ / ZWNJ (`ি` + ZWNJ, `্` + ZWNJ) | stubbed | c000105 | 1.4 |
| 7 | Chandrabindu auto-fix | stubbed | c000106 | 1.4 |
| 8 | Toggle-on-backspace (old/ANSI only) | stubbed | c000108 | 1.4 |
| 9 | Word boundary, space handling, punctuation commit | stubbed | c000010, c000110 | 1.3 |
| 10 | Dead keys and escape (`\\`) | stubbed | — (needs oracle) | 1.4 |

## Annotation

- **Corpus cases** names the hand-written scaffolding case that describes each
  behaviour. Those cases use `"source": "hand"` and are *not* parity evidence;
  they are replaced by oracle output before the behaviour can be marked done.
  The ids are the fixed-layout Jatiya cases in `tests/corpus/`. The Phase 0
  phonetic ids (`c000001`–`c000008`) moved to `tests/corpus-phonetic/` because
  the phonetic engine is not ported; they are outside the runnable gate and
  are not listed as evidence here.
- Behaviours 4 and 10 have no hand-written case on purpose: writing a
  plausible-looking expectation for them from memory would create a case that
  passes for the wrong reason. They wait for the oracle.
- Bengali digits and the full kar set (Appendix C) are engine data, not
  behaviour switches; c000009 pins only that digits pass through the engine
  path.
- WP 1.3 implemented the modern engine in `crates/avro-core/src/modern.rs`:
  conjuncts, hasanta rules, kars and chandrabindu order, reph, length mark,
  word boundaries, backspace units. Those statuses stay `stubbed` because the
  evidence is still hand-written unit tests (R-D5), not Delphi output —
  behaviours 2, 6, 7 and 10 additionally need the old-style engine (WP 1.4).
- WP 1.4 ported the old-style engine (`crates/avro-core/src/old.rs`) for
  Unicode: the kar run, pre-base buffering, the conjunct that takes a pending
  kar, the delimiter flush, backspace that pops one press, and the hasanta
  vowel-prefix rules. Behaviour 8's "toggle on backspace" is now implemented as
  far as Unicode goes (cancelling a buffered kar); the ANSI visual-order toggle
  still waits for the converter (R-D9, R-D13).
- `corpus run` now drives `ModernEngine` / `OldEngine` on the shipped Jatiya
  fixture instead of `StubEngine`. That makes the hand cases executable, not
  observed: every row above remains `stubbed` until a `"source": "delphi"`
  case exists (R-D5).
- c000102 types `v g j`, the natural logical reph sequence; the Jatiya fixture
  has no single reph key, so this case does not exercise the separate
  "reph moves in front of the consonant" path (the unit test does). c000105
  covers `্` + ZWNJ only; ZWJ and the other Shift-dependent variants stay out
  of capture for the reason in `oracle/README.md` ("Limits of what this can
  capture").

## Sample-corpus caveat

Every case in `tests/corpus/` today is derived from this plan, not from a
Delphi build. The final text is self-consistent with the edit stream in each
case (the runner replays the edits), but the *edits themselves* are
expectations, not observations. Do not quote a green `corpus run` as evidence
of parity until the corpus says `"source": "delphi"`.
