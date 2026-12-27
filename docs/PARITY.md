# Behaviour parity checklist

The ten behaviours of plan §5.2. The rule for this file: a behaviour moves off
`stubbed` only when the corpus (not an opinion) shows the Rust engine matching
the Delphi engine's edit stream for it — see `docs/DECISIONS.md` R-D5.

| # | Behaviour | Status | Corpus cases | Work package |
| --- | --- | --- | --- | --- |
| 1 | Consonant + hasanta + consonant (conjunct) | **done** | c000201, c000301 | 1.3 |
| 2 | Reph — visual reorder, logical append | **done** (both halves: logical append on Jatiya, move-in-front on Bornona) | c000102, c002001, c002002, c002003, c002004, c002005, c002006, c002007, c002008, c002101, c002102, c002103, c002104, c002105, c002106, c002107, c002108 | 1.4 |
| 3 | Pre-base kars `ি ে ৈ` — buffered in old style, appended in Unicode | **done** (old + modern, plus the independent vowel on the same keys) | c000202, c000211, c000302, c000311, c000406, c000502, c001005, c001006, c001105, c001106, c001401, c001402, c001403, c001404, c001501, c001502, c001503, c001504 | 1.3 / 1.4 |
| 4 | Post-base kars `ী ু ূ ৃ` | **done** (old + modern: `ু ৃ` unshifted, `ী ূ` shifted, `ৄ` AltGr) | c000601, c000602, c000603, c000604, c000701, c000702, c000703, c000704, c000801, c000802, c000803, c000804, c000805, c000806, c000901, c000902, c000903, c000904, c000905, c000906 | 1.3 |
| 5 | `ো` / `ৌ` split and recombine | **done** (both) | c000206, c000306, c000413, c000504, c000507 | 1.3 |
| 6 | ZWJ / ZWNJ (`ি` + ZWNJ, `্` + ZWNJ) | **done** (old + modern, both joiners, both positions) | c000207, c000307, c001003, c001004, c001010, c001103, c001104, c001110, c001201, c001202, c001203, c001204, c001205, c001206, c001301, c001302, c001303, c001304, c001305, c001306, c001413, c001513 | 1.4 |
| 7 | Chandrabindu auto-fix | **done** (both) | c000205, c000305, c000411, c000505, c000508, c000515 | 1.4 |
| 8 | Toggle-on-backspace (old/ANSI only) | **done** (old Unicode kar cancel, ANSI glyph pop) | c000212, c003002, c003102 | 1.4 |
| 9 | Word boundary, space handling, punctuation commit | **done** (space, literal punctuation commit, shifted punctuation, reph-tail backspace; both; TSF shell verified live) | c000208, c000308, c000405, c000409, c000414, c000503, c000510, c000511, c000512, c000513, c000516, c000605, c000606, c000607, c000608, c000705, c000706, c000707, c000708, c000807, c000808, c000809, c000810, c000907, c000908, c000909, c000910, c001007, c001008, c001009, c001107, c001108, c001109 | 1.3 |
| 10 | Dead keys and escape (`\\`) | **done** for escape (an unmapped key releases a buffered kar); dead keys are not in a typed layout at all | c001601, c001602, c001603, c001604, c001605, c001606, c001607, c001608, c001609, c001610, c001701, c001702, c001703, c001704, c001705, c001706, c001707, c001708, c001709, c001710 | 1.4 |

## Annotation

- **Corpus cases** names the cases that carry `source: delphi` and prove each
  behaviour. Hand-written scaffolding cases (`source: hand`) are not parity
  evidence; they remain until a delphi case covers the behaviour (R-D5).
- Behaviour 10 is captured for its escape half: `c001601`–`c001610` and
  `c001701`–`c001710` carry `source: delphi` and prove that an unmapped key
  releases a buffered kar. Its dead-key half cannot be captured from a typed
  layout at all - a dead key belongs to `clsAvroPhonetic` -> `clsE2BCharBased`,
  which reads keys rather than a layout document - so the engine's
  dead-key handling stays pinned by unit tests rather than by a case that would
  pass for the wrong reason.
- Bengali digits and the full kar set (Appendix C) are engine data, not
  behaviour switches; c000009 pins only that digits pass through the engine
  path.
- WP 1.3 implemented the modern engine in `crates/avro-core/src/modern.rs`:
  conjuncts, hasanta rules, kars and chandrabindu order, reph, length mark,
  word boundaries, backspace units. WP 1.4 ported the old-style engine
  (`crates/avro-core/src/old.rs`): the kar run, pre-base buffering, the conjunct
  that takes a pending kar, the delimiter flush, backspace that pops one press,
  the hasanta vowel-prefix rules, and the ANSI visual stream (`ansi_mirror`).
- The Delphi oracle now covers both engines for space flush, word-start and
  reph-tail backspace, double-hasanta ZWNJ, chandrabindu reorder, the e-kar→e-kar
  commit, the hasanta→vowel precedence, the post-base kar on an already-typed
  consonant, the chandrabindu+hasanta+consonant ordering, the length-mark→OU-kar
  path, the is-this-a-pending-kar question, and — since the harness can hold a
  modifier for a press — the shifted post-base kars (`ী`, `ূ`), the AltGr
  `ৄ`, and the shifted delimiters. The ANSI converter has its own block (15),
  the ANSI edit streams have block 11, and block 13 is the Unicode comparison.
- `corpus run` now drives `ModernEngine` / `OldEngine` on the shipped Jatiya
  fixture instead of `StubEngine`. That makes the hand cases executable, not
  observed: a row moves off `stubbed` only on the strength of the `source:
  delphi` cases listed above (R-D5).
- c000102 types `v g j`, the natural logical reph sequence; the Jatiya fixture
  has no single reph key, so this case does not exercise the separate
  "reph moves in front of the consonant" path (the unit test does). c000105
  covers `্` + ZWNJ only; `্` + ZWJ is capturable now (Shift+`oem3`) but has
  not been captured yet.

### Completed in this round (post-base kar + literal-delimiter capture block)

Captured from the Delphi engine with `oracle/AvroOracle.exe` on the shipped
`tests/fixtures/national-jatiya.layout.json`, unshifted only:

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

### Completed in this round (Shift-holding capture path)

`oracle/src/AvroOracle.dpr` now takes a modifier suffix on each key press in
`keys.tsv` (`83s` = Shift+S, `69a` = AltGr+E). The engine still decides what a
modifier means — the harness only answers the two OS calls the engine asks
(`GetAsyncKeyState`, `GetKeyState`), inside its own process, which is what
holding the key down does for the shipped build. Caps Lock is forced off so a
capture cannot depend on how the machine was left.

- **Shifted post-base kars (row 4):** `কূ` (j,Shift+S), `ক্ + ঊ` (j,g,Shift+S →
  hasanta replaced), `কী` (j,Shift+D), `ক্ + ঈ` (j,g,Shift+D → hasanta
  replaced), and the AltGr `ৄ` both plain (j,AltGr+E) and after a hasanta
  (j,g,AltGr+E → appended, not replaced). Case ids c000801–c000806 (old),
  c000901–c000906 (modern).
- **Shifted delimiters (row 9 sub-case):** `ক<` and `ক_` from j,Shift+comma and
  j,Shift+minus, and the cluster forms ক্ত< / ক্ত_. Case ids c000807–c000810
  (old), c000907–c000910 (modern).
- **Shifted letters (rows 3, 6, 9):** the shifted pre-base `ৈ` (j,Shift+C) and
  the hasanta it replaces (j,g,Shift+C → `1|ঐ`) — the old engine buffers the kar
  and emits no edit while the modern one appends it, which is the buffering
  rule pinned in row 3 (c001005/c001105, c001006/c001106). ZWJ after a
  consonant, after a hasanta, and blocking a conjunct (j,g,Shift+oem3,j) cover
  the other half of row 6 (c001003, c001004, c001010, c001103, c001104,
  c001110). The shifted literals `!` and `>` commit a pending word exactly as
  their unshifted forms do (c001007–c001009, c001107–c001109).
- **Pre-base kar + joiner (row 6):** `ি` then ZWNJ (j,d,oem3) or ZWJ
  (j,d,Shift+oem3) commits `কি‌` / `কি‍`; across a hasanta the kar dissolves into
  `ই` first and the joiner follows it (`1|ই` then the joiner), which is the
  hasanta-then-kar rule row 3 pins, now on the joiner path too. Holding the
  joiner after the kar and then typing `ক` shows the joiner surviving a later
  press unchanged. Old and modern differ only in the empty edit the old engine
  emits while it buffers the kar (c001201–c001206, c001301–c001306).
- **Shift+AltGr on the kar keys (row 3 sub-case):** Shift+AltGr+D/C/S put the
  *independent* vowels `ঈ ঐ ঊ` on the keys whose unshifted forms are the kars
  `ি ৈ ু`. They append after the consonant without replacing it (`কঈ`, `কঐ`,
  `কঊ`), and after a hasanta they append *behind* it (`ক্ঈ`) — no erase. That
  is the dividing line against row 3's shift case, where j,g,Shift+C dissolves
  the kar into `ঐ` and erases the hasanta (`1|ই`) — an inserted kar is not an
  inserted vowel (c001401–c001404, c001501–c001504). Old and modern agree on
  every one, because none of them is a buffered kar.
- **Shift+AltGr glyphs (no behaviour):** `ৠ ৱ ৡ ৣ ৲ ৎ` on A, F, L, Q, 4, 6 and
  `ৎ` behind a hasanta (c001405–c001412, c001414, c001505–c001512, c001514).
  They only confirm the layout lookup reaches the fourth modifier state; the
  edit stream is one insertion per press.
- **Escape and unmapped keys (row 10):** Escape emits no edit of its own, but in
  old style it *releases the buffered pre-base kar*: `j,d,escape` → `0|ক`, an
  empty field for the buffered `ি`, then `0|ি` — the kar appears at Escape, not
  at the kar key. Modern style has nothing to release (`0|ক`, `0|ি`, empty).
  The capture also shows this is **not Escape's own behaviour**: the same
  sequence with F1 in its place (`f1`, virtual key 0x70, which the Jatiya
  layout has no glyph for) releases the kar identically (c001609/c001709,
  c001610/c001710). What matters is that the press produced no layout glyph;
  Escape merely qualifies, because no key in this layout is unmapped except the
  keys outside the map.
- **Dead keys (row 10):** there is nothing to capture, and that is the finding.
  `DeadKey` exists only in the phonetic engine — `TAvroPhonetic.ResetDeadKey`
  forwards to `TCharBased.ResetDeadKey` (`clsE2BCharBased`) — while the typed
  layouts never read it, which the port already records in `modern.rs`
  ("`DeadKey` is not read any more"). No layout fixture carries a dead
  key, and no `SAV_E2B`-free path stores the backslash the checklist names. Dead
  keys therefore belong to the phonetic work package, not to behaviour 10 of a
  typed layout.
- **Reph (row 2), two layouts:** Jatiya has no reph key — reph is `v` then `g`
  (র + ্) — so its edit stream is a plain append and the *font* shapes the reph
  over the consonant: `j,v,g` → `0|ক`, `0|র`, `0|্`. The move-in-front branch
  needs a layout whose key text is `র্` on its own, which Bornona has on
  Shift+F: `j,Shift+F` → `1|র্জ` (erase the consonant, retype it behind the
  reph), `j,a,Shift+F` → `2|র্জা` (erase consonant + kar), and backspace on the
  tail restores the consonant (`j,Shift+F,backspace` → `3|জ`). Old and modern
  agree on all sixteen Bornona presses, which also brings a second layout into
  the corpus (c0020xx, c0021xx).
- **All seven shipped layouts (blocks 12 and 14):** Avro Easy, Bijoy, Bornona,
  Kyo Arabic Easy, Munir Optima, National (Jatiya) and Probhat are each a
  fixture; block 12 is four presses per style (c0032xx, c0033xx) and block 14
  adds ten more per style — conjunct, bare hasanta, kar on a conjunct, pre-base
  kar, ZWNJ, space, backspace, punctuation commit and double hasanta
  (c0036xx old, c0039xx/c0040xx modern). It is what lets the reader's
  "supports the shipped layouts" claim be tested instead of asserted (R-D18).
- **ANSI output mode (blocks 11 and 13, not a checklist row):** the harness
  takes `ansi` as a fifth argument, and Jatiya captured in that mode differs from
  Unicode in the ledgers, not only the bytes — `j,d` emits the kar at once
  (`0|K`, `0|w`) where Unicode old style buffers it, ZWNJ emits nothing because
  Bijoy has no byte for it, and a punctuation commit erases one unit more
  (`1|,`). Both engines emit those streams and the twelve presses per style are
  corpus cases (`c003001`–`c003012` old, `c003101`–`c003112` modern); all 24
  match. Block 13 is the same keys in Unicode for comparison, not a gate
  (R-D19).

  **One deliberate departure from the Delphi capture (R-D61).** The shipped
  engine's modern style bound a pre-base kar *backwards* over the consonant
  already typed, so `j,d` re-typed the consonant after the kar (`1|wK`). The
  port no longer does: ANSI runs the same Unicode state machine as Unicode mode
  and converts only at the output boundary, with one exception — a pre-base kar
  (`ি`, `ে`, `ৈ`) typed after existing text stays at the caret for the next
  consonant instead of pulling backwards. `j,d` is therefore `0|K`, `0|w`, and
  `চির` + `ি` + `দ` + `ন` completes `চিরদিন`. The affected modern cases
  (`c003103`, `c003105`, `c005302`, `c005303`, `c005304`, `c005306`,
  `c005309`, `c005310`, `c005902` and the six layouts' block-16 rows) were
  re-captured to the append-at-caret stream, so the corpus still gates the port
  byte for byte — against the agreed stream, not the superseded one. The
  old-style engine already put the kar on screen before its consonant, so its
  22 scripts and every block 11/17/19 old row are unchanged.
- **ANSI on every layout (blocks 16 and 17):** block 16 repeats block 14's ten
  presses per style in ANSI for the six layouts block 11 never reached (Avro
  Easy, Bijoy, Bornona, Kyo Arabic, Munir Optima, Probhat — `c0051xx` modern,
  `c0052xx` old, 10 cases each bar Kyo Arabic's 4), and block 17 is a Jatiya
  stream that commits three words with space, backspaces across the boundary and
  ends on a punctuation commit (`c0053xx` modern, `c0054xx` old). All 128 new
  cases match, and they caught one: the old engine's ANSI backspace is Delphi's
  `AnsiVisualPop` — the cheapest Unicode tail whose conversion pops the last
  glyph — so a conjunct typed `C` `্` `C` goes as one glyph (`j,g,k,backspace`
  old: `1|—` then `1|`, buffer `ক`), where the port had deleted one code point
  and re-diffed.
- **Held modifiers and reph/phala tails in ANSI (blocks 18 and 19):** block 18
  holds Shift, AltGr and Shift+AltGr on Jatiya in ANSI — a shifted kar and
  hasanta, AltGr's `ৄ`, the shifted punctuation literals, the Shift+AltGr
  punctuation the layout file leaves empty (so the key stays the host's), and a
  backspace behind a modified key (`c0057xx` modern, `c0058xx` old). Block 19 is
  the tails: `j,v,g,k` (reph + consonant) and its backspace, a bare word-final
  `র্`, the ra-phala `ক্র`, the ya-phala `ক্য` and a joined ya-phala, each with
  its backspace (`c0055xx` modern, `c0056xx` old). The reph-tail backspace is
  what they caught: Delphi erases the converted width of the three-character
  tail and types the consonant again (`2|Z`) instead of diffing the surviving
  word, and the old engine now does the same. Block 20 presses one more key
  after each of those backspaces (`c0059xx` modern, `c0060xx` old): it is what
  shows the engine's screen baseline survives the edit, rather than diffing the
  next key against the glyph that just left.
- **Held modifiers on every layout, modifiers inside the tails, and the splice
  (blocks 21 to 24):** block 21 holds Shift, AltGr and Shift+AltGr on the six layouts block 18
  did not reach — a shifted conjunct, an AltGr vowel, the shifted punctuation
  literals, Shift+AltGr punctuation (the host's key) and a backspace behind a
  modified press (`c0061xx` modern, `c0062xx` old). Block 22 puts the modifier
  inside a reph or phala tail on Jatiya — a shifted kar on the tail, the tail's
  backspace followed by a modified key, a ra-phala and a ya-phala with an AltGr
  vowel (`c0063xx`/`c0064xx`). Block 23 is the kar pressed on its own: at a word
  start, after a letter (the attached form), twice, and before a space
  (`c0066xx`/`c0067xx`). They caught two old-engine bugs: a streamed kar took
  the word-initial glyph after a letter (`Rˆ` where Delphi streams `R‰` —
  `StreamGlyph` probes with two consonants), and a second press of the same kar
  put nothing on screen instead of a second glyph. Block 24 then covers the
  splice: a second, *different* pre-base kar while ink is live, its backspaces,
  and the consonant that binds only the last press (`c0068xx`/`c0069xx`) —
  `j,ে,ি,j` is `R‡wR`, which needs `AnsiSplice`'s anchor to keep the frozen
  glyph in the position it was typed at.
- **The ANSI definitions are data-driven external assets (block 15, per
  version; R-D61, R-D63):** `AvroOracle convert ansi … <mapping.json>` captures
  what `clsUnicodeToBijoy2000` returns with `Ansi V1` … `Ansi V7` loaded
  (`converted.15.v1.tsv` … `v7`, same 239 strings as the built-in capture).
  The definitions are proprietary local `.json` files, read at runtime from
  `%APPDATA%\Avro\assets\ansi_mappings`, `assets\ansi_mappings` / `mappings`
  beside the executable (or under the working directory in a checkout) and
  the legacy mapping folders. They are not tracked in git and no longer
  embedded with `include_str!`. The encoding menu is built from the valid
  files actually found (their file stems); when none exist it shows a single
`Default` row that runs the compiled ANSI V2 (Bijoy Modern) fallback table
  (`fallback_encoding()`), so an empty install still types ANSI.
  `avro-ansi::encoding` parses one into an `AnsiEncodingDefinition`
  (`Metadata`, `Constants`, `PreReplacements`, `FullFormReplacements`,
  `PostReplacements`, `VowelRules`, `ConsonantGroups`, `RaPhalaGroups`,
  `RfolaRules`, `KarCorrections`) and runs the same stages as the engine: a
  file is an override layer over the compiled table (`Constants`),
  `VowelRules` resolve through `ConsonantGroups` in the `pre`, main and `post`
  passes, and `RfolaRules` do the `MatchRfola` tail match and its fallback.
  An unresolved `#{Macro}` or a malformed `#$XXXX` is refused with
  `AnsiLoadError` instead of becoming literal text. `convert_with` matches
  **239/239 on every one of the seven versions**; `tests/mapping_files.rs`
  holds that against the captures, which are private with the app and stay
  gitignored (R-D21), so the test stands down on a clone without them.
  `tests/encoding.rs` covers the runtime loader and the compiled fallback;
  optional tests read local V1/V2/V6 files when they are present and stand
  down otherwise.

  The active encoding is configuration, not a constructor argument:
  `AvroConfig::output.ansi_encoding` (default `Default`) names it by the
  discovered file stem or the compiled fallback, the Tools menu and the Global
  Output page select it from the discovered rows, `Import Mapping…` adds a
  validated `.json` to `%APPDATA%\Avro\assets\ansi_mappings`, and a change
  bumps `config_version` so the hook and TSF sessions reload the table live.
  `AvroConfig::ansi_encoding_definition()` loads the discovered file through
  `load_ansi_encoding_from_path` or returns `fallback_encoding()` when the
  selection is `Default` / matches no file.

  The engines type with the mapping they are given too: `AnsiMapping` (in
  `avro-core`, default = the built-in table) is set through
  `Engine::set_ansi_mapping` or the inherent setter on both engines, and every
  conversion the engine makes — the word diff, the kar run, the backspace
  ladder, and the candidate rows a shell renders through
  `Session::render_output` — goes through `AnsiMapping::convert`.
  `tests/ansi_mapping.rs` types with a file whose ক is `X` and shows the edit
  follows it; `tests/encoding.rs` shows `load_ansi_encoding_from_path` picking
  a file's own glyph and the compiled `Default` table converting Bijoy Modern.

- **Typing under each version matches the real engine (per version, 44 rows
  each):** the harness's engine mode takes a mapping file as its sixth argument,
  so the Jatiya ANSI key scripts of blocks 11 and 14 were replayed with each of
  the seven files (`oracle/capture/edits.{modern,old}.versions.vN.tsv`) and
  imported into `tests/corpus-versions/vN/` (local and private, like the
  captures). `avro-cli corpus run tests/corpus-versions/vN --ansi-mapping <file>`
  is 44/44 on all seven — 22 modern and 22 old key scripts, the edit streams
  included, not just the final text. One finding this exposed: a file fills the full-form tables, so its
  engines collapse ক্ত to the file's glyph (`³` under V1) where the built-in
  table spells it `K—`; `convert_engine_with` now runs those stages for a file
  and still skips them for the compiled table.
- **The converter that half needs is ported (block 15):** `AvroOracle.exe
  convert ansi` captured `TUnicodeToBijoy2000.Convert` itself for 238 strings —
  every glyph the seven layouts can type plus these sequences — and
  `avro-ansi::delphi` reproduces all 238 byte for byte, where `poriborton`
  differs on 16 and panics on one (R-D20). The engines call its unprepared
  `convert_engine` entry point, because they never reset the converter's
  table-driven full forms.
- **Anusvara (no row of its own):** j,Shift+Q → `কং` and j,g,Shift+Q → `ক্ং`
  captured for both engines as c001001/c001002 and c001101/c001102. They are
  filed here rather than under a row because the checklist has no anusvara
  behaviour: it is a plain glyph on a shifted key, and the captures show no
  reorder.

## The phonetic engine (WP-04)

The layout id `avrophonetic*` opens a `Session` now. `Session` routes it to
`PhoneticEngine` (`crates/avro-core/src/phonetic_engine.rs`), which keeps the
keys typed since the word began, asks `avro-phonetic` — the `rupantor` port of
OpenBangla's Avro grammar, the table the shipped Avro Phonetic uses — what they
spell, and sends the difference from the previous rendering as one `Edit` per
key (R-D25).

| Behaviour (Pascal routine) | Status | Evidence |
| --- | --- | --- |
| One key, one diff edit (`ParseAndSendNow`) | **ported** | c000001–c000007, unit tests |
| Shortcut / modifier / caret keys pass through and forget the word (`MyProcessVKeyDown`) | **ported** | unit tests |
| Space and Enter commit the word and belong to the host (`ProcessSpace`, `ProcessEnter`) | **ported** | unit tests |
| Backspace pops a key, dissolves a trailing reph, then walks back into the committed text (`DoBackspace`) | **ported** | c000003, c000008, unit tests |
| ANSI output through the Bijoy table (`OutputIsBijoy`) | **ported** | unit tests |
| The grammar itself: reph (`rr`), conjuncts, kars, `ঁ`, digits, punctuation | **ported** (by `rupantor`, plus the Borno-style special-sequence overlay) | c000001–c000007, exact-Unicode unit tests |
| Candidate list from the dictionary, ranked against the transliteration (`ParseAndSend`, in `riti`'s order) | **ported** — not parity, no capture | `suggestion.rs`, unit tests, `avro_engine_suggest`, C smoke |
| Emoji candidates from an emoticon, a shortcode or a Bengali name (riti's tables, `emojicon`) | **ported** — not parity, no capture | `avro-dict` lookups, `suggestion.rs` tests, C smoke |
| Suffix expansion: a dictionary base plus a plural or case ending (`kothagulo`) | **ported** — not parity, no capture | riti's table, `split_suffixes`, `join_suffix`, tests |
| Learned choices rank a committed candidate first (`ParseAndSend`, the learned store) | **ported** — not parity, no capture | `learned.rs`, `Session::learn`, `suggestion.rs` tests, `avro_engine_learn*` |
| Abbreviation table (`ParseAndSend`) | **not ported** — a shell concern, no capture | — |
| Auto-correct on a range of keys (`FAutoCorrect`), `DetermineZWNJ_ZWJ` | **not ported** | — |

“Ported” here means the Rust engine does what the Pascal routine does; it does
not mean parity, because there is no capture to compare against. The oracle
harness drives a layout document through `TGenericLayoutModern` /
`TGenericLayoutOld`; the phonetic engine is a different class reached through
the main form and its preview window, and `AvroOracle.dpr` has no mode for it.
So `tests/corpus-phonetic/` sits outside the parity job: every case in it is
`"source": "hand"`, a unit test in `avro-cli` replays it so it cannot rot, and
R-D5 keeps all of it out of the ledger above. The CI job will take the
directory in with `--compare delphi` the day the harness learns this engine.

Deviations worth naming while the oracle has no phonetic mode:

- `rupantor` is the ordinary grammar, so a rule the Delphi table has and this
  one does not (or spells differently) changes the output. The special
  punctuation sequences are an explicit narrow overlay: `,,`, `,.` and `,..`
  follow Borno's hasanta forms, a colon run emits one visarga per colon, and
  a backtick changes only the final visarga to an ASCII colon. The corpus pins
  what the Rust build does, which is the point of running it, not evidence
  about the Delphi build.
- The grammar ignores the layout document: `clsE2BCharBased` reads keys, not a
  key map, so a phonetic session opens on any layout id that routes to it.
  `Session::style` is recorded and ignored — one grammar, one mode.
- The candidate list is the engine's (`Session::suggestion`, R-D26, R-D27)
  but it is not the Pascal's: it ranks `upodesh`'s words by distance from the
  transliteration, adds `emojicon`'s emoji for the keys and those words,
  attaches `riti`'s endings to a base word, and offers the autocorrect and
  English entries the shell hands it. Since R-D44 a word the user has committed
  for the same keys ranks above one they never chose; the two pinned rows (the
  word the composition shows, then the raw keys) are not affected. The preview
  window, the picks it shows and
  the file it writes stay the shell's; `keys()` and `preview()` are what such a
  window reads. The TSF shell draws one (R-D35) from `Session::suggestion` and
  feeds it the two tables R-D26 left to the shell: `%APPDATA%\Avro\autocorrect.json`
  is read at activation and `picks.json` is written when a row is committed
  (R-D36). The learned store is one more file the shell owns —
  `%LOCALAPPDATA%\AvroRust\learned.json` — and the engine only ever sees its
  text (R-D44). The tables are the shell's files, not a Pascal ledger: no corpus
  case reads them, because the engine already ranks their entries in `avro-core`.
- `ProcessEnter` commits like a space, but the Pascal trims `CommittedBanglaT`
  to 500 characters only in `ProcessSpace`; this engine trims on both. Nothing
  past 500 characters is ever read back, so the difference is bounded memory,
  not a different edit.

## The Windows shell (WP-07)

`crates/avro-tsf` is the text service that puts the engine inside Windows
applications. It adds no behaviour of its own to this ledger: every key it
sees becomes one `KeyEvent`, every answer becomes one `Edit`, and the shell
applies the edit as a TSF composition (R-D30, R-D31). A row above that is
*ported* is ported in the shell too, as far as the engine is concerned.

What the shell does own is the hand-off, and that is checked by hand rather
than by a capture: switching the profile on and off, ending a composition on
focus loss, `Escape` and `Ctrl+Backspace` inside a word, shortcuts and the
Windows key passing through, dead keys staying with the keyboard, and the
32-bit and 64-bit DLLs typing the same text. The checklist is in
`crates/avro-tsf/README.md`; it is the gate for WP-07 and no corpus job can
replace it, because the oracle harness never loads a TSF service.

## Sample-corpus caveat

Most cases in `tests/corpus/` today are derived from this plan, not from a
Delphi build. The final text is self-consistent with the edit stream in each
case (the runner replays the edits), but the *edits themselves* are
expectations, not observations — except where the row above says **done**.
Do not quote a green `corpus run` as evidence of parity for a `stubbed`
behaviour; the rule is R-D5.

### Still open

No row of the ten-behaviour table is stubbed: every behaviour in it has a Delphi
capture behind it, in both styles, and all seven shipped layouts are replayed
(1713 cases, 1344 of them ANSI). The held-modifier depth pass (blocks 25 and 26)
presses every key the seven fixtures give a Shift, AltGr or Shift+AltGr glyph —
after `j` (ক), so the glyph meets live ink — and adds the Shift+AltGr press
on the punctuation keys that define no glyph. What the checklist still does
**not** cover:

- Block 13 remains a Unicode reference for reading the two modes side by side,
  not a gate.
- The phonetic engine has no oracle: see the section above. Its rows are
  "ported", never "done", until `AvroOracle.exe` grows a phonetic mode. (It is
  also where `DeadKey` lives — `clsAvroPhonetic` → `clsE2BCharBased` — which is
  not a typed layout at all.) The learned-word store now sits in that same
  place: it is ported and pinned by unit tests, and no capture can compare it
  because a capture has no user and no profile.
- Shift+AltGr on the punctuation keys, where the layout files no glyph at all.
- The fixtures define no numpad keys, so `NumPadBangla` stays covered by unit
  tests rather than by a capture.
- The abbreviation table (`ParseAndSend`'s `Abbreviations`) stays unported. It
  is a shell concern like the autocorrect table, and no fixture supplies one.


## Windows input backends and live settings (R-D57–R-D59)

The corpus proves the platform-neutral engine's edit streams; it cannot prove
host input wiring. These behaviours are pinned by crate unit tests and the
workspace gates instead:

- **One `Session`, two backends.** TSF and the low-level hook both drive
  `avro_core::Session` configured through `avro_config::AvroConfig` and
  `Session::apply_settings`. Hot-reload across Phonetic, Modern, Old and ANSI
  (layout/style/mapping changes reset the word; learned words survive) is
  pinned in `avro-core` tests.
- **No double typing.** `avro_hook::arbitration::decide` is checked over all
  mode/environment combinations; TSF focus yields, non-TSF foregrounds fall
  back to the hook, and unavailable backends pass keys through. Global hotkeys
  and Ctrl/Alt/Win shortcuts pass through untouched.
- **Hook edit planning.** `avro_hook::plan` turns one engine `Edit` into
  backspace down/up pairs followed by UTF-16 `KEYEVENTF_UNICODE` pairs,
  including stateful `erase > 0` and astral surrogate pairs; injected and
  own-tagged events (`dwExtraInfo`) are ignored.
- **Settings persistence and IPC.** Saving the dialog writes `dialog` and the
  typed `config` object atomically, preserves typed-only fields, bumps
  `config_version` and publishes it in `Local\AvroConfigSync`; TSF and the hook
  reload on the next key when a newer version is observed.
- **Fixed layouts via TSF/hook.** Unicode and ANSI/Bijoy fixed layouts are
  configurable from the shared schema, with the layout document and ANSI
  mapping resolved by `avro-config`; the TSF range planner covers
  erase-before-caret and the hook covers stateful deletion.

Still requiring manual/live verification on Windows: actual foreground
switching between TSF and non-TSF hosts, caret positioning of the candidate
popup via `GetGUIThreadInfo` with mouse/foreground fallbacks, and the settings
dialog's Input engine group in a running window.
