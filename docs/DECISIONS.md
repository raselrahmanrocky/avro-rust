# Standing decisions — avro-rust

What is decided, why, and what would change it. Entries marked **provisional**
have not been answered by the maintainer yet; they are recorded so that a later
session inherits a decision it can argue with instead of an assumption it
cannot see.

| # | Decision | Status |
| --- | --- | --- |
| R-D1 | A separate repository (`avro-rust`), MPL-2.0 | in force |
| R-D2 | Windows TSF first; macOS and Linux after parity | provisional |
| R-D3 | Unicode-first; ANSI/Bijoy in v1.1 | provisional |
| R-D4 | Slint Top Bar, Tauri Settings/Converter — Phase 3 | provisional |
| R-D5 | The Delphi oracle corpus is the parity gate, built by the maintainer | provisional (binding) |
| R-D6 | `resolver = "2"` although edition 2024 defaults to resolver 3 | in force |
| R-D7 | The engine's dependencies are declared before they are used | in force |
| R-D8 | Deviations from the plan's literal signatures | in force |
| R-D9 | WP 1.1 ports `BanglaChars` only; `uBufferTransform` is the DRM unit | in force |
| R-D10 | The key-name port keeps the Delphi prefix quirk and the legacy names | in force |
| R-D12 | Layout keys are keyed by `(virtual key, suffix)`, not by name | in force |
| R-D13 | The modern engine ports the Unicode half first | superseded |
| R-D14 | `DeadKey` is not ported into the modern engine | in force |
| R-D15 | `Edit` says whether the key is consumed (`swallow`) | in force |
| R-D16 | Modern and old style both stay first-class | in force |
| R-D17 | OpenBangla's own Rust crates are the dependency, not a second port | in force |
| R-D19 | ANSI/Bijoy output is captured and now ported | in force |
| R-D20 | The Delphi converter is ported, and it is the engine's conversion | in force |
| R-D21 | An `Ansi V1` … `Ansi V7` file is the table, and it is read, not compiled in | in force |
| R-D22 | CI runs the gate, and the corpus job is the parity gate | in force |
| R-D23 | A shell holds a `Session`; the `Engine` trait stays a key interface | in force |
| R-D24 | The C ABI carries text and values, never ownership | in force |
| R-D25 | The phonetic engine is a grammar over the typed keys, and its corpus is not parity evidence | in force |
| R-D26 | The candidate list is built on demand, in `riti`'s order, from the keys typed | in force |
| R-D27 | Emoji candidates come from `emojicon`, riti's own data crate | in force |
| R-D28 | Suffix expansion uses `riti`'s table and join rules | in force |
| R-D29 | The JSON layout schema is the only layout format, using the legacy slot names and literal values | in force |
| R-D30 | The TSF shell plans keys and ranges before it touches COM | in force |
| R-D37 | A second Bangla word list adds words and spellings `upodesh` misses | in force |
| R-D38 | The candidate card is drawn once, in `avro-ui`, and every shell blits it | in force |
| R-D39 | The candidate list starts on the preedit, and nothing is picked for the user | in force |
| R-D40 | In phonetic mode the raw keys are the second candidate | in force |
| R-D41 | The card has no shadow, and its theme follows Windows | in force |
| R-D42 | The card is as wide as its longest word, up to the screen | in force |
| R-D43 | The key sink claims a key only when it owns text | in force |
| R-D44 | A committed candidate is learned, and the core owns the store but no file | in force |
| R-D45 | Every "the user moved on" signal finishes the word and takes the card away | in force |
| R-D46 | The Top Bar is an optional Slint target, and its state needs no display | in force |
| R-D61 | ANSI conversions are data-driven from V1–V7 JSON definitions, and ANSI typing runs the Unicode state machine | in force (bundling superseded by R-D63) |
| R-D63 | ANSI mapping definitions are external runtime-discovered JSON assets, with a compiled `Default` fallback | in force |

---

## R-D1: A separate repository, MPL-2.0

**Decision.** The rewrite lives in its own repository, `avro-rust`, licensed
MPL-2.0. The Delphi project and its private `Avro-Dev` repository are not
modified, not read for code, and not published from here.

**Why.** The rewrite replaces the codebase rather than living beside it in the
same tree, and two independent release flows in one repository would make the
existing publish gates (which assert over the whole tree) ambiguous. MPL-2.0
matches Avro and `riti`, and keeps file-level copyleft rather than the
project-wide copyleft a GPL dependency would impose.

**What it binds.** No file of this repository may be added to the Delphi tree
without a decision here. `keys/`, `Secrets/`, `AvroEncoEngine/` and the
maintainer tooling never appear in this repository.

**What would change it.** A decision to fold the engine back into `Avro-Dev`
(for example to share the dictionary assets directly).

**Evidence.** Plan §2.1; the maintainer's answer of 2026-11-29.

---

## R-D2: Windows TSF first (provisional)

**Decision.** The first shell is a TSF text service; the macOS IMK bundle and
the Linux IBus/Fcitx5 engines follow once the corpus shows parity.

**Why.** TSF removes the class of bug that started the rewrite — the edit is a
range replacement inside an edit session, so a host application never sees a
backspace (plan §0, §6.7). Windows is also where the current user base is.

**What it binds.** No macOS/Linux shell work before Phase 4. The `avro-tsf`
crate stays a stub until Phase 2.

**What would change it.** A maintainer decision to prioritise macOS, which
would also move the signing/notarisation prerequisite earlier.

---

## R-D3: Unicode-first, ANSI in v1.1 (provisional)

**Decision.** v1 ships Unicode output only. The ANSI/Bijoy path (mapping plus
stateful reorder and `EraseCount`) ships in v1.1.

**Why.** ANSI is only meaningful with a legacy font and cannot be previewed
while composing; shipping it half-tested would put the visual-order engine in
the critical path of a first release. The corpus needs ANSI cases eventually
(Appendix C), so the crates exist from Phase 0.

**What it binds.** `OutputMode::Ansi` is not reachable from a shell in v1. The
engine half landed ahead of v1.1 as R-D19, and `tests/corpus` now carries the
block-11 ANSI cases: the schedule above is about exposing it in a shell, not
about whether the engine can produce it.

**What would change it.** User demand for Bijoy output at v1, or a maintainer
decision to match the Delphi feature set exactly at first release.

---

## R-D4: Slint Top Bar, Tauri Settings (provisional)

**Decision.** Slint for the always-on-top Top Bar; Tauri v2 for Settings and
the Converter.

**Why.** The Top Bar is small, always resident and must not drag a webview into
a host-adjacent surface; the settings trees are form-heavy and benefit from a
web UI. Both are revisitable because Phase 3 owns them.

**What it binds.** Nothing yet — `avro-ui` is a stub. Deciding this before
Phase 3 would freeze a choice with no code behind it.

---

## R-D5: The Delphi oracle corpus is the parity gate (binding)

**Decision.** A behaviour counts as ported only when the Rust engine matches
the Delphi engine's edit stream on a corpus the Delphi harness produced
(`"source": "delphi"`). Hand-written expectations are scaffolding, not parity.

**Why.** The plan's §5.5 rule: any mismatch is a Rust bug until proven
otherwise. Hand-written cases encode what we *believe* the Delphi engine does,
which is exactly the assumption a rewrite must not be graded against.

**What it binds.** `corpus run` exits non-zero while any case mismatches. The
hand scaffolding now runs through the real fixed-layout engines and can be
gated without `--report-only`, but that is still not parity: Phase 1 cannot be
declared done without the oracle, and `--compare delphi` refuses to run until a
`"source": "delphi"` case exists.

**What would change it.** Nothing — this is the mechanism that makes the port
safe. Only the harness itself can change.

**Blocker.** The Delphi harness needs a Delphi build on Windows
(`HANDOFF_FOR_AI.md` §6); the maintainer owns it.

---

## R-D6: `resolver = "2"` although edition 2024 defaults to resolver 3

**Decision.** The workspace keeps `resolver = "2"` as plan §3.1 specifies,
rather than the resolver 3 that edition 2024 crates default to.

**Why.** The plan is the contract here, and resolver 3's practical difference
is MSRV-aware version selection — which matters once there is a dependency
graph to select versions in. Pinning it now would decide a policy (what MSRV we
honour) that nobody has stated.

**What it binds.** Nothing until dependencies land. Revisit at the first
non-path dependency, together with an MSRV statement.

**What would change it.** A stated MSRV policy for the project.

---

## R-D7: The engine's dependencies are declared before they are used

**Decision.** `avro-core` declares `avro-layout`, `avro-ansi`,
`avro-phonetic` and `avro-dict` in Phase 0 even though most of them are stubs.

**Why.** The dependency rules of plan §3.2 are a property of the graph, not of
the current code. Hiding a planned edge until it is used makes a forbidden edge
(layout depending on the OS, core depending on async) easy to introduce by
accident and hard to review.

**What it binds.** `cargo deny` reviews the graph, not the call sites.
`avro-core` must never gain `windows`, `objc2`, `glib`, `tokio` or an I/O crate.

**What would change it.** Nothing.

---

## R-D8: Deviations from the plan's literal signatures

**Decision.** Two small deviations, both recorded here rather than silently:

1. `State::last_char` is `Option<char>` rather than the plan's `char`, so
   "no character yet" is explicit instead of a `'\0'` sentinel.
2. `LayoutId` and `TypingStyle` live in `avro-layout` and are re-exported by
   `avro-core`, because §3.2 makes `avro-core` depend on `avro-layout` and the
   reverse edge would be a cycle.

**Why.** A sentinel character in a state machine that will be serialised into
crash reports is a debugging trap; and a cycle is a build error, not a style
choice.

**What it binds.** `Edit`, `KeyEvent`, `Engine`, `State`, `OutputMode`,
`KarState` and `DeadKey` keep the plan's shapes exactly; the corpus format is
unchanged.

**What would change it.** A plan revision that moves the layout types.

---

## R-D9: WP 1.1 ports `BanglaChars` only; `uBufferTransform` is the DRM unit

**Decision.** Work package 1.1 ports `BanglaChars.pas` — 98 code-point
constants and four predicates — into `avro_core::chars`. The second unit the
plan names, `uBufferTransform`, is **not** ported.

**Why.** In the Delphi tree, `Units/uBufferTransform.pas` is not a text-buffer
transform at all: it is the crypto layer of the AvroEnco/DRM subsystem —
`TransformBuffer` is AES-256-GCM decryption, `SealBuffer` the matching
encryption, plus HMAC-SHA512 and an obfuscated constant-time compare inside
`uAvroShieldVM`. Its only callers are `uAvroShield.pas` and
`uAvroShieldCodec.pas`, and it depends on `uAvroShieldTypes` and
`uEncoReader`. Porting it would put a subsystem the plan excludes (`D6`:
AvroEnco/DRM excluded from the Rust build) into a public repository, and would
drag maintainer-only units along with it.

The *text* buffer behaviour the WP name suggests has no unit of its own: it
lives in the layout classes the plan already schedules as WP 1.3
(`clsGenericLayoutModern`) and WP 1.4 (`clsGenericLayoutOld`).

**What it binds.** WP 1.1 is closed by `chars` alone: constants and
`is_vowel`, `is_pure_consonant`, `is_kar`, `is_modifier_or_joiner`, each with
unit tests. No behaviour of the engine changes, so no corpus case is added.

**What would change it.** A maintainer decision to port the DRM layer as a
separate, explicitly scoped package — which is a licensing and security
decision, not a port. Absent that, any future "buffer transform" work is named
after the unit it actually ports.

**Evidence.** `BanglaChars.pas` (288 lines, MPL-2.0) and the `uses` clause of
`uBufferTransform.pas` (`uAvroShieldTypes`, `uEncoReader`); `plan §1.2`, `D6`
of `HANDOFF_FOR_AI.md`.

---

## R-D10: The key-name port keeps the Delphi prefix quirk and the legacy names

**Decision.** `avro_layout::keymap` reproduces `GetCharForKey` exactly, including
the fact that digits resolve through the **logical**-shift branch (Caps Lock XOR
Shift) rather than the true-shift branch that the Pascal code appears to intend.
Key names stay in the legacy vocabulary (`Key_A_Normal`, `Num0`,
`Key_OEM1_ShiftAltGr`) instead of being redesigned.

**Why.** `GetCharForKey` prefixes every name with `Key_` and then compares
`KC_Key = '1'`, `KC_Key = '0'` — comparisons that cannot be true once the prefix
is applied, so the digit branch is dead code and digits fall through to the
letter branch. On a US keyboard with Caps Lock on and Shift not held, a digit
therefore resolves to `Key_1_Shift`, not `Key_1_Normal`.

The corpus is generated by the Delphi engine, so "fixing" this in Rust would
produce a mismatch on every such keystroke — a mismatch that looks like a port
bug while the port is the part that is right. The quirk is also cheap to keep:
one branch in one function.

**What it binds.** `keymap` is a fidelity port, not a clean-room design. Any
change to the shift rule is a behaviour change and needs a corpus case that the
oracle agrees with; until the oracle exists, the Pascal function is the spec.

**What would change it.** An oracle-confirmed decision to change behaviour (for
example if the quirk turns out to be unreachable because the shell never reports
Caps Lock to the layout path). That would be a new decision, made with a corpus
case, not a tidy-up.

**How the two shifts are computed.** `KeyboardFunctions.pas:256` defines
`IsLogicalShift` as `IsTrueShift xor IsKeyToggledOn(VK_CAPITAL)`, except that
`IgnoreCapsLock = 'YES'` leaves the physical Shift alone; `IsTrueShift` is just
`IsKeyDown(VK_SHIFT)` (lines 249–268). That derivation lives once, in
`KeyState::logical_shift`, and `KeyState` stores the observations (Shift, Caps
Lock) rather than the derived flags, so no shell has to re-derive them.

**Evidence.** `KeyboardLayoutLoader.pas` lines 80–300 (`GetCharForKey`);
`crates/avro-layout/src/keymap.rs`, tests
`digits_follow_logical_shift_because_of_the_prefix_quirk` and
`caps_lock_changes_letters_but_not_oem_keys`.

---

## R-D12: Layout keys are keyed by `(virtual key, suffix)`, not by name

**Decision.** `Layout::keys` is a `BTreeMap<(u32, Suffix), String>`. The legacy
names (`Key_A_Normal`) exist at the file boundary and in diagnostics, never on
the key path.

**Why.** The Delphi loader builds the name with string concatenation for every
keystroke and indexes a `TDictionary<string, string>` with it. Plan §11.3 forbids
allocation on the key path after warm-up, and a `format!` per keystroke is
exactly that — it also puts the allocator inside a TSF edit session. A virtual
key is a `u32` and a suffix is a cheap enum, so the lookup needs no string at
all and `character_for` cannot allocate.

**What it binds.** A loader must translate names to slots (`parse_legacy_name`)
and report names it cannot translate instead of dropping them (`Parsed::
ignored_keys`). Any new source of layouts has to do the same translation.

**What would change it.** Nothing foreseeable: this is the shape that makes the
latency and allocation budgets reachable. A different suffix set would change
`Suffix`, not the keying.

**Evidence.** `crates/avro-layout/src/lib.rs` (`Layout`),
`crates/avro-layout/src/keymap.rs` (`Suffix`, `parse_legacy_name`).

---

## R-D13: The modern engine ports the Unicode half first

**Status.** Superseded by the ANSI port described in R-D19. The decision below
records why the first landing stopped at Unicode; both output modes are now
implemented.

**Decision (historical).** `ModernEngine` (WP 1.3) implements
`clsGenericLayoutModern` for Unicode output only. With [`OutputMode::Ansi`] it
produced `Edit::noop` and left the buffer alone.

**Why.** The ANSI half of that file is not a formatting choice: every erase
count and every ledger entry goes through `UnicodeToBijoy2000.Convert`, and one
Bangla letter is several Bijoy bytes (`ই` = `\xA3z`, `উ` = `v\xFEz`). Porting
it means porting that converter and its stateful re-shaping, which is its own
work package (plan §6.7, R-D3). Emitting logical-order Unicode into a legacy
font would be worse than doing nothing, and emitting half-converted text would
be worse still.

**What it bound.** Until WP 1.5, an ANSI shell could not ship against this
engine and the corpus could not contain ANSI cases. That wait is over:
`set_mode(Ansi)` now emits the converted diff and the block-11 cases run.

**What changed it.** `avro-ansi`'s converter (R-D20) and the ledger branches
of `DoBackspace` and `ParseAndSendNow` were ported; see R-D19.

**Evidence.** `crates/avro-core/src/modern.rs`,
`test ansi_mode_emits_the_converted_diff`, and
`tests/corpus/avro-jatiyo.modern.ansi.jsonl`.

---

## R-D14: `DeadKey` is not ported into the modern engine

**Decision.** `clsGenericLayoutModern`'s `DeadKey` field, `DeadKeyChars` table
and `IsDeadKeyChar` are not ported.

**Why.** They are dead in the source. The only branch that read `DeadKey` was
the old `if DeadKey then` wrapper around automatic vowel formation, and the
comment where it was removed says the wrapper is gone: the block now asks
"is a pure consonant immediately before the cursor *now*" instead. Every
remaining `DeadKey := True/False` writes a field nothing reads, and both arms of
`IsDeadKeyChar` return the same string to the caller — the flag differs, the
text does not. Porting it would add state to every crash report that cannot
affect an edit.

**What it binds.** If a future layout or corpus case shows a behaviour that
needs the flag, the evidence has to be a Delphi observation, not this port.

**What would change it.** A source revision where some branch reads `DeadKey`.

**Evidence.** `clsGenericLayoutModern.pas` lines 569–1000 (`MyProcessVKeyDown`,
where every `DeadKey` assignment lives and none is read), lines 549–566
(`IsDeadKeyChar`, identical results in both arms).

---

## R-D15: `Edit` says whether the key is consumed

**Decision.** `Edit` carries `swallow: bool`. `noop()` means "the host types
this key"; `swallow()` means "change nothing and consume the key"; `passing()`
on an edit means "apply this text **and** let the host type the key as well".

**Why.** Old style has two states the previous shape could not express. A
backspace with only a buffered kar pending changes nothing on screen, but the
host must not delete a character — that is `swallow()`. And a delimiter with a
buffered kar behind it needs both the kar text *and* the host's own newline or
space — that is `passing()`. Without the flag a shell has to guess, and the two
guesses produce either a swallowed character or a duplicated delimiter.

**What it binds.** Every shell: apply the edit, then pass the key on unless
`swallow`. The corpus runner does not model key passing, so a `swallow` with an
empty edit is simply "no document change" there.

**What would change it.** A composition API that can express "commit the
preedit and pass the key" directly, which is what TSF shells will want anyway.

**Evidence.** `crates/avro-core/src/edit.rs`; `crates/avro-core/src/old.rs`
(backspace cancelling a kar, delimiter flush);
`tests/jatiya_old_end_to_end.rs`.

---

## R-D16: Modern and old style both stay first-class

**Decision.** The two typing styles keep two engines — `ModernEngine` and
`OldEngine` — with separate state machines, both maintained. Which one a shell
builds is decided by `dispatch::route` (the `clsLayout` rule), never by folding
one engine into the other.

**Why.** They are different algorithms, not two settings of one: modern appends
and rewrites the tail, old holds pre-base kars in memory and pops them one press
at a time. A layout declares which styles it supports (`TypingStyle`), and
`FullOldStyleTyping` chooses per user. Merging them would put both state
machines behind one flag on the hot path and make every rule read as "if old
then… else…", which is exactly the shape the Pascal avoided by having two
classes.

**What it binds.** Shared machinery goes in `typing` (window, settings, diff,
`InsertKar`), so the two engines cannot drift on it; anything style-specific
stays in its own file. A layout that supports both styles needs both engines to
agree on the character level, which `both_engines_read_the_same_layout_the_same_way`
pins.

**What would change it.** A third style, which should get a third engine rather
than a third branch.

**Evidence.** `crates/avro-core/src/{modern,old,typing}.rs`,
`crates/avro-core/src/dispatch.rs`,
`crates/avro-core/tests/jatiya_old_end_to_end.rs`.

---

## R-D17: OpenBangla's own Rust crates are the dependency, not a second port

**Decision.** Where OpenBangla already ships a behaviour as a Rust crate, the
port depends on that crate instead of re-deriving it:

| Crate | Backed by | Licence | What it supplies |
| --- | --- | --- | --- |
| `avro-phonetic` | [`rupantor`](https://github.com/OpenBangla/rupantor-rs) 0.3 | MPL-2.0 | Avro Phonetic's rule table and parser |
| `avro-dict` | [`upodesh`](https://github.com/OpenBangla/upodesh) 0.4 | MIT | the FST word list and the phonetic pattern match |
| `avro-dict` | [`mul`](https://github.com/OpenBangla/mul) 0.1 | MIT | noun stemming, so a suggestion can be matched against an inflected word |
| `avro-dict` | [`dhoni`](https://github.com/OpenBangla/dhoni) 0.1 | MIT | the romanised search key of a Bengali word |
| `avro-ansi` | [`poriborton`](https://github.com/OpenBangla/poriborton) 0.2 | MIT | the built-in Unicode → Bijoy 2000 table |

`poriborton` converts one way and covers one encoding, which settles a
question `avro-ansi` had left open: the shipped app's `AnsiVersion` is the
**name of a user mapping file** (the unit keeps it, the picker lists files, the
registry stores the file name), so `V1`–`V7` are not built-in tables. The enum
now says so: `AnsiVariant::Bijoy2000` is the built-in default and converts;
every named variant reports `MappingFileNeeded`, and `to_unicode` stays
unported because both `poriborton` and `clsUnicodeToBijoy2000` only go
Unicode → ANSI.

Two crates stay out: `engreji` is **not published on crates.io** (only the git
repository), and `deny.toml` closes `unknown-git`, so it cannot be a dependency
without a vendoring decision; `riti` is the whole input method library and is
read as the behaviour reference, not linked.

For emoji the crate is [`emojicon`](https://github.com/mominul/emojicon) (MIT,
0.5) rather than `emoji-cheat-sheet`: it answers all three lookups an emoji
picker needs — emoticon (`B-)` → 😎), GitHub name (`cool` → 😎, 🆒) and Bengali
name (`কুল` → 🆒, 😎) — from compiled-in data, and it has no dependencies of its
own. `avro-ui` depends on it and exposes those three lookups as
`avro_ui::emoji` (a library path only; the widget is still Phase 3), with each
table built once per process.

One caveat recorded rather than worked around: emojicon's own docs lag its
data — `:-]` is documented as 😊 but the 0.5 table answers 😃 — and the table
is what a user sees, so `avro_ui::emoji` returns it unchanged.

**Why.** The rewrite's job is the engine and the shells, not a second copy of
tables that already exist in Rust, are published, and are the ones OpenBangla
Keyboard ships. Both licences are on plan §2.1's allow-list and pass
`cargo deny`; MIT is compatible with this repository's MPL-2.0.

**What it binds.** `avro-core` gains `rupantor`, `upodesh` and `poriborton`
transitively (`fst`, `once_cell`, `serde_json`, `stringplus`); none of them is
an OS, I/O or async crate, so R-D7's rule still holds. The two table-backed
crates are built once per process behind a `OnceLock` — no file is read on the
key path. Two upstream sharp edges are handled rather than papered over:
`avro-phonetic` passes non-ASCII input through unchanged, because `rupantor`
0.3 slices by byte and panics on anything multi-byte; and `avro_dict::stem`
documents that `mul` strips an inflection only from the **precomposed** `য়`
(U+09DF), not from `য` + nukta. Both are bug notes about the dependencies, not
behaviours of Avro.

**MSRV.** The workspace stays at 1.85. `upodesh` and `poriborton` declare
1.63, `emojicon` 1.56, `rupantor`, `mul` and `dhoni` declare none; all sit
below the workspace MSRV, so resolver 2
(R-D6) keeps their versions pinned by `Cargo.lock` rather than re-selected by
MSRV. This is the revisit R-D6 asked for at the first non-path dependency.

**What would change it.** An upstream crate that stops building, takes a
security advisory, or diverges from the shipped Delphi behaviour on a corpus
case. A divergence is a bug to file upstream, not a reason to fork quietly.

**Evidence.** `crates/avro-phonetic/src/lib.rs`, `crates/avro-dict/src/lib.rs`,
`crates/avro-ansi/src/lib.rs`, `crates/avro-ui/src/lib.rs`, `Cargo.toml`,
`deny.toml`.

**The Windows shell has no such crate.** Three sources were checked before
`crates/avro-tsf` was written by hand, and none replaces it:

| Source | Licence | What it gave |
| --- | --- | --- |
| [`windows`](https://crates.io/crates/windows) 0.101 | MIT OR Apache-2.0 | the `#[implement]`, `ITfTextInputProcessorEx`, `ITfKeyEventSink` and `ITfEditSession` bindings the shell calls; no TSF lifecycle |
| [`imekit`](https://crates.io/crates/imekit) 0.2 | MIT OR Apache-2.0 | a client-side bridge to a system IME (IBus, IMK); its Windows half is not a text service, so nothing to link |
| [`ime-rs`](https://github.com/saschanaz/ime-rs) | MIT OR Apache-2.0, not on crates.io | the same shape this shell has — a class factory, key sink, edit session — and it confirmed the machine-hive registration and `<category>\<CLSID>` key layout |

`ime-rs` is the MS sample IME ported, so it carries the sample's dictionary and
candidate engine; taking the crate would mean taking an English/Chinese IME
and deleting most of it. What it and BornoTSF (GPL-3.0-or-later, technique
only, never transcribed) agreed on — the profile API call sequence and the
category tree — is what `windows/registration.rs` does, written here against
the documented contract. The shell itself stays in this crate because every
decision it makes is a call into `avro-core`'s `Session`.

## R-D21: An `Ansi V1` … `Ansi V7` file is the table, and it is read, not compiled in

**Decision.** `avro-ansi::mapping` parses one of the seven mapping files the app
ships in `assets` and the converter runs from it: `Mapping::from_json` reads
`Constants` (every `A_…` name, its category and its ANSI text, in the file's own
`#$XXXX` / `#{A_Name}` notation) and the three replacement lists
(`PreReplacements`, `FullFormReplacements`, `PostReplacements`), and
`delphi::convert_with` / `convert_engine_with` take that `Mapping` instead of the
built-in table. `to_ansi(…, Bijoy2000)` and `convert` still mean the built-in
table, so every earlier capture keeps its meaning.

**Why.** The shipped app has no compiled-in version: `uAnsiEngineManager` parses
a file and the converter's whole table becomes that file's, so a version is a
file and nothing else. A rewrite that only knows the built-in table types the
wrong glyphs as soon as the user picks another version.

**A file overrides, it does not replace.** `uAnsiEngineManager` keeps the
compiled registry and the file supplies overrides (`AnsiOverrides`), so an empty
`Value` means "keep the built-in glyph" — V3's `A_Taka` is empty and ৳ still
becomes `$` — and a row may give only one side (V7's `A_Dari` has a `Value` and
no `UnicodeKey`). The loader starts from the built-in table and applies only
non-empty values; reading a file as a complete table loses those rows.

**The rule sections are applied, not approximated.** All three run the way
`Convert` runs them: `VowelRules` as three passes over the u/u-u/rri kars — the
`pre` pass on raw Unicode before `DeNormalize`, the main pass after
`ReArrangeReph`, and the `post` pass after `Consonants`, each occurrence
resolved by `FindBestClusterMatch`/`MatchGroupLength` against `ConsonantGroups`
and `RaPhalaGroups` with the `matchMode`/`process` fields honoured; `RfolaRules`
as `MatchRfola`'s tail match (context group first, then `replaceLen`, then the
hardcoded fallback); and `KarCorrections` before the sanitising pass.

**A file turns the full-form tables on; the default does not.** The engines in
the shipped app never call `ResetAnsiToDefaults`, which is why the built-in
captures assemble ক্ত from its stages (`K—`). Loading a file fills those tables
the way the settings load does, so the engines collapse it to the file's single
glyph (`³` under V1). `convert_engine_with` therefore runs the full-form stages
for a mapping that came from a file and skips them for the compiled table — the
built-in corpus is unchanged by this, and the per-version typing captures below
would disagree otherwise.

**Where this stands, measured.** `AvroOracle convert ansi <texts> <out>
<mapping.json>` loads a file too, so each version has its own captured truth
(`oracle/capture/converted.15.v1.tsv` … `v7`, same 239 strings as
`converted.15.tsv`). Against those the converter matches **239 of 239 on all
seven versions**, and `tests/mapping_files.rs` holds it there (the test stands
down when the app checkout is absent, because the mapping files live there and
the captures live here).

The harness's engine mode takes a mapping as its sixth argument, so a version is
captured *by typing* as well: `oracle/capture/keys.{modern,old}.versions.tsv`
(the Jatiya ANSI scripts of blocks 11 and 14) replayed with each file gives
`edits.{modern,old}.versions.vN.tsv`, imported into
`tests/corpus-versions/vN/`. `avro-cli corpus run tests/corpus-versions/vN
--ansi-mapping <file>` matches **44 of 44 on all seven versions** (22 modern, 22
old key scripts), the built-in run stays `tests/corpus` at 729/729, and
`oracle/README.md` has the loop.

**A session picks one.** `avro-core` carries an `AnsiMapping` (built-in by
default, `Arc`-backed because a mapping is large and copied per engine), settable
through `Engine::set_ansi_mapping` and the inherent setter on both engines; every
conversion an engine makes goes through `AnsiMapping::convert`, so the word diff,
the kar run and the backspace ladder all follow the selected file.
`avro-cli` reads the file (the conversion crates take text, never the
filesystem) and `--ansi-mapping <file>` types the corpus with it;
`tests/ansi_mapping.rs` types with a file whose ক is `X` to show the edits
follow it. It is *not* part of `TypingSettings`: that struct is `Copy` and is
written by the settings dialog, while the mapping is the version picker's
choice — one value per engine, switched the way `uAnsiEngineManager` switches
them.

**The definitions stay external and untracked.** R-D61 briefly bundled and
tracked the seven files; R-D63 supersedes that half: the definitions are
proprietary local assets again, read at runtime from the executable's mapping
folders or the user's profile, and never committed. `.gitignore` keeps
`V1` … `V7` and `assets/ansi_mappings/` out of a commit, and
`no_private_mapping_file_lives_in_this_repository` in `tests/mapping_files.rs`
fails if one appears in the tree.

**Their output is private with them.** A capture taken with one of those files
tells you that file's glyphs, so `converted.15.v1..v7.tsv`,
`edits.*.versions.vN.tsv` and `tests/corpus-versions/` are kept local and
gitignored, and the checks that read them stand down when they are absent;
`no_private_mapping_output_is_tracked` fails if one is ever staged. The last
line is `.githooks/pre-push` (enable with `git config core.hooksPath .githooks`),
which inspects the commits a push would publish and refuses the ones carrying a
table or a capture, so a `git add -f` still cannot reach a remote. The per-
version numbers above (239 conversion rows, 44 typed streams) are therefore
owner-machine checks, not something a clone can reproduce without the tables.

**A switch is not a keystroke.** `set_ansi_mapping` resets the session rather
than re-converting the live word: the glyphs on screen were made by the old
table, so a mirror recomputed from the new one would claim glyphs the screen
does not have and the next diff would erase nothing. The app rebuilds its engine
when the version changes, and so does this.

## R-D20: The Delphi converter is ported, and it is the conversion the engine uses

**Decision.** `avro-ansi` carries the default tables and stage pipeline of
`clsUnicodeToBijoy2000` (MPL-2.0, `legacy-delphi-converter/`): the 191-entry
registry (`src/bijoy2000_table.rs`, generated from `InitializeAnsiRegistry`, with
name, category, Bengali label and ANSI bytes) and `src/delphi.rs`, which applies
the same stages in the same order — kar-inclusive full forms, de-normalisation,
numbers, kar rearrangement, reph arrangement, the three post-base kars, full
forms, remaining kars and vowels, the r-phala/Z-phala/hasanta pass, the two
half-form passes, consonants and `FinalTouch`. `to_ansi(…, Bijoy2000)` returns
its output; `poriborton` stays only as the measured baseline in the test.

**Why.** The shipped app converts through this unit, so parity with it — not with
another implementation of the same chart — is the requirement. The two are close
but not identical: against 238 captured strings `poriborton` differs on 16 and
panics on one, and a panic reachable from a keystroke is not shippable.

| input | Delphi converter | poriborton |
| --- | --- | --- |
| `য` + nukta | `q` | `h` (no de-normalisation) |
| `্` + `র` | `ª` | empty |
| `ক` + hasanta + `ু` | `Kz` | `K&z` |
| `শ্রদ্ধা` | `kÖ×v` | `kª×v` |
| `ৄ` | empty | **panic** |

**How it is checked.** `AvroOracle.exe convert ansi` (a harness mode with no
layout and no engine) captured `TUnicodeToBijoy2000.Convert` over every glyph the
seven shipped layouts can type plus the sequences the ANSI edit-stream block
needs — `crates/avro-ansi/tests/data/bijoy2000_converter.tsv`, 238 pairs.
`tests/delphi_converter.rs` asserts the port reproduces all 238 byte for byte and
records the 16 rows where the dependency does not.

**What it binds.** The four stages a mapping file turns on are not ported, because
the default table leaves them empty: `VowelRules` and `RfolaRules` are loaded
from JSON (`VowelRules := nil` in `ResetAnsiToDefaults`), so the vowel-rule passes
are no-ops and the r-phala keeps its hard-coded glyph choice. Loading a user
mapping file remains a work package. The engines use the unprepared pipeline
through `convert_engine`; see R-D19 for the two modes.

## R-D19: ANSI/Bijoy output is captured, and now ported

**Decision.** The oracle harness takes an optional fifth argument — `unicode`
(the default) or `ansi` — which sets Avro's `OutputIsBijoy` before the engine
runs. Block 11 captures National (Jatiya) in ANSI for both styles, and block 13
captures the same keys in Unicode so the two can be read side by side. The
block-11 captures are now corpus cases: `avro-cli oracle import --mode ansi`
writes `tests/corpus/avro-jatiyo.old.ansi.jsonl` and
`tests/corpus/avro-jatiyo.modern.ansi.jsonl`, and `corpus run` executes them
instead of refusing a mode other than `unicode`.

**Why.** ANSI is not the Unicode edit stream re-encoded, which is what would
have made a converter on top of the Unicode engine sufficient. The captures
show the ledgers themselves differ:

| keys | old, Unicode | old, ANSI |
| --- | --- | --- |
| `j,d` | `0|ক`, *(buffered)* | `0|K`, `0|w` — the kar is emitted at once |
| `j,oem3` | `0|ক`, `0|‌` | `0|K`, *(nothing)* — no Bijoy byte for ZWNJ |
| `j,g,188` | `0|ক`, `0|্`, `0|,` | `0|K`, `0|&`, `1|,` — the commit erases one more unit |
| `j,g,d` | `1|ই` | `1|B` |

and in modern style a pre-base kar is retyped **in front of** the consonant,
which needs an erase the Unicode engine does not make (`j,d` → `0|ক`, `0|ি` in
Unicode, `0|K`, `1|wK` in ANSI). Erase counts are Bijoy characters, where one
Bengali letter is often several bytes, so a translation layer would have to
rebuild the units the engine keeps in Unicode — that is the port, not a wrapper
around it.

**The engine halves.** Both engines now emit the captured streams. The modern
engine keeps its Unicode buffer and converts **both** sides before the
`ParseAndSendNow` diff, so a pre-base kar re-shapes the consonant in front of
it; its backspace follows the committed ledger and the reph-tail branch with
converted erase widths. The old engine cannot keep a Unicode buffer as the
screen truth, because its pre-base kar is ink before it is committed: `Core`
carries `ansi_mirror` (`AnsiMirror`), a press appends the kar's converted
glyph, and a later batch appends only the part not already on screen. A
delimiter moves the word into a committed ledger and leaves the delimiter to
the host; a pending-kar backspace erases exactly its glyph, and a ledger
backspace erases one Unicode unit with a prefix or suffix diff, whichever is
cheaper, so a leading kar disappears without re-typing the consonant. All 24
block-11 cases match the captured edits and their replayed final text.

**The gate now spans every layout.** Block 16 repeats block 14's ten presses per
style in ANSI for the six layouts block 11 never reached — Avro Easy, Bijoy,
Bornona, Kyo Arabic, Munir Optima and Probhat, into
`tests/corpus/<layout>.<style>.ansi.jsonl` (`c0051xx` modern, `c0052xx` old) —
and block 17 is a Jatiya stream that commits three words with space, backspaces
across the boundary and ends on a punctuation commit (`c0053xx` modern,
`c0054xx` old). 152 ANSI cases replay, up from 24.

**A capture fix: the old pop is a ladder.** Four of the new cases failed at
first (`j,hasanta,k,backspace` on Avro Easy, Bijoy, Bornona and Probhat, old
style). In ANSI the Delphi buffer follows the screen, so its backspace is
`AnsiVisualPop`: it scores the Unicode tails of one to six code points by
`AnsiDiffOps` — erase plus insert characters of the conversion — and applies the
first cheapest, which is usually "the last glyph went and nothing moved". A
conjunct is therefore peeled as a pair: `জ্ক` + backspace deletes both code
points and sends `1|`, where deleting only the consonant sent `1|&` and put the
hasanta back on screen. The port now walks the same ladder; the Unicode side of
the engine is unchanged.

**Modifiers and tails (blocks 18 and 19).** Block 18 holds Shift, AltGr and
Shift+AltGr on Jatiya in ANSI (`c0057xx` modern, `c0058xx` old), including the
punctuation the layout file leaves empty at Shift+AltGr — the key stays the
host's — and a backspace behind a modified key; block 19 holds the reph and
phala tails with their backspaces (`c0055xx` modern, `c0056xx` old). The
tails caught a second correction: `DoBackspace`'s reph branch converts the
three-character tail for the erase width and types the saved consonant, so
`j,v,g,k,backspace` is `2|Z`, not the whole-word diff the port emitted (which
erased one glyph). Phala tails and their backspaces already matched.

Block 20 types one more key after each tail backspace (`c0059xx` modern,
`c0060xx` old), and that is where a second half of the rule showed: the edit
leaves the screen equal to the buffer's conversion, so the old engine's
`ansi_mirror` — its baseline for the next key's diff — has to be reset to
`convert(buffer)` in the same press. Leaving it at the stream that was just
popped (which is what Delphi's own branch does, harmlessly there, because
`ParseAndSendNow` recomputes from the buffer when no ink run is live) made the
next key erase two characters and retype the word (`c006001` wanted `0|K`).

**Modifiers everywhere, and the kar's own glyph (blocks 21 to 24).** Block 21
repeats the modifier pass on the six layouts block 18 did not reach, block 22
puts a modifier inside a reph or phala tail on Jatiya, and block 23 presses a
pre-base kar on its own (word start, after a letter, twice, before a space).
Two old-engine corrections came out of them. A streamed kar must render the
*attached* form once a letter is on screen: Delphi's `StreamGlyph` probes with
two consonants (`Convert("কর" + kar)` keeps first + glyph + last), so `জ` + `ৈ`
is `R‰`, not the word-initial `Rˆ`. And every press of a kar is its own ink —
`জ` + `ৈ` + `ৈ` is `R‰‰`, and one backspace pops one of them — so the run now
records a glyph per press (`KarPressAns`) and the backspace erases exactly the
last one.

**The splice anchor (block 24).** `j,ে,ি,j` is `R‡wR`: the second, *different*
kar (`ি`) is not appended to the screen at all, it waits as ink, and when the
consonant binds it the glyph goes into the buffer (`জকি` → `RwR`) while the
first kar's `‡` stays where the user put it. That is `AnsiSplice`: the buffer's
conversion is split after the anchor's conversion (`KarAnchor`/`KarAnchorConv`,
the text the ink was typed behind) and the ink (`KarInkRun`) goes in between.
The port now keeps that screen-side state (`ink`, `ink_anchor`,
`ink_anchor_conv`) next to the Unicode buffer, trims only the *bound* press from
the ink, and runs the splice in the emit path, in the backspace ladder's
candidate conversions and in the word wipe — the ladder needs it too, because a
candidate is scored as the spliced text, not the bare conversion (`c006706`:
the frozen `‰` has to survive the backspace of the key typed after it). Keys
that end a run without binding it no longer copy the run into the buffer: the
run is already ink, so only the new text is typed and the splice keeps the ink
in place.

**The converter was part of the port.** `poriborton` follows the same chart but
not the same choice on every row: measured against the captured Delphi
converter (`AvroOracle.exe convert ansi`, block 15) it differs on 16 of 238 rows
and panics on one (`ৄ`). The port of `clsUnicodeToBijoy2000`'s registry and of
its `Convert` pipeline now lives in `avro-ansi` and matches all 238 — see R-D20 —
so `to_ansi` no longer goes through `poriborton`; the dependency is kept as the
comparison baseline in the test.

The engines call `convert_engine`, not `convert`: they never call
`ResetAnsiToDefaults`, so the two table-driven full-form stages stay inert.
That is why `ক্ত` reaches the screen as `K—` (the second-half form of `্ত`)
even though `Convert("ক্ত")` is `³`; the captured edit streams were produced in
this unprepared mode. The 238 captured converter rows still exercise `convert`
only.

The captures also caught a real port bug: `ReArrangeReph` moves a reph only
when a character follows its hasanta, so a word-final `র্` is a ra-phala and
stays put (`Convert("কর্")` is `Ki&`). The port had treated it as movable and
answered `K©`; `tests/delphi_converter.rs` now pins the final-reph case.

**One capture correction.** Block 11 spells virtual key **1** where the key
list means an unmapped key (the same behaviour as F1). Virtual key 1 is the
left mouse button and has no layout name; the importer keeps the raw key and
spells it `unmapped`, and `corpus run` maps that name back to VK 1. The TSV
captures are unchanged.

**What it binds.** Blocks 11 and 16–19 are imported; block 13 remains a
reference for reading the two modes side by side, not a corpus gate. The
captures stay authoritative: when an engine and a capture disagree, the port is
wrong — which is how the pop ladder above was found. R-D3 (Unicode first, ANSI
in v1.1) still stands. The ANSI corpus runs only for fixed layouts; a phonetic
layout has no ANSI engine half.

---

## R-D22: CI runs the gate, and the corpus job is the parity gate

**Decision.** `.github/workflows/gates.yml` runs every check the gate names:
fmt and clippy on one Linux job, `cargo test --workspace` on Linux, Windows and
macOS, `corpus validate` and `corpus run --compare delphi` as their own job,
`cargo deny check` with `cargo audit`, and a build matrix that checks the
32-bit Windows target and releases the four 64-bit ones. It files under the
existing `gates` name, so it is both the `gates` and `ci` workflow.

**Why.** The differential job still ran `--report-only`, with a comment saying
to drop the flag once `"source": "delphi"` cases existed. They exist: all 729
cases in `tests/corpus` are captured (718 Delphi, 11 hand scaffolding), and a
mismatch is exactly the port bug the corpus was built to catch (R-D5). A
report-only gate would have let one through.

**Why the tests run on three systems.** R-D2 ships the Windows shell first,
but the engine is platform-neutral, and a test that needs a Windows API would
be a boundary break the matrix finds. The corpus job stays on one system: its
inputs are committed files.

**What it binds.** `tests/corpus` must stay runnable on a fresh clone. The
corpus in a private mapping version (R-D21) is not in CI, because its inputs
are not in the repository; `oracle/README.md` keeps that loop local.
`workflow_dispatch` is on so a branch can be re-run by hand. What would change
it: a CI budget that cannot afford the macOS runners, in which case the
Windows job keeps the platform coverage and macOS moves to nightly.
---

## R-D23: A shell holds a `Session`; the `Engine` trait stays a key interface

**Decision.** `avro_core::Session` owns the active engine and the state a
shell sets — layout, style, output mode, `TypingSettings`, `AnsiMapping` and
`dispatch::KeyboardMode` — and routes every setter onto whichever engine
`dispatch::route` selected. Its one key call is `Session::key(KeyEvent)`.

**Why not widen the trait.** `Engine` is what the corpus runner, the tests
and the future C ABI are written against, and a settings setter is not a key
event: `ModernEngine::set_settings` and `OldEngine::set_settings` are inherent
methods because a settings change never touches the word. Adding them to the
trait would make every engine implement storage that two of three already
have, so the state lives in the facade and is *replayed* onto an engine when
the route changes.

**Rebuild, do not mutate.** `TypingStyle` selects the engine type (R-D16), so
a style switch builds a fresh `OldEngine` or `ModernEngine` and replays the
settings, mode and mapping onto it. A change of any of these, and of the
mapping, starts a new word — the rule `ResetBuffer` already enforces for a
layout switch. `set_settings` is the exception: the engines keep the word, so
the facade does too.

**`SysDefault` answers `noop`.** `KeyboardMode::SysDefault` passes every key
to the host, which is what the Delphi dispatcher does when Bengali input is
off; `Phase::Test` and `Phase::Up` are answered the same way whatever the
mode. A refused switch (a style the document does not declare) leaves the
session untouched.

**What it binds.** `Session::new` takes the parsed `Layout`, not a path:
`avro-core` does no I/O, so the shell reads the document. The phonetic route
takes its own engine (R-D25, added in WP-04); until then `Session::new`
returned `LayoutError::UnknownLayout` for it rather than opening a session
that types nothing.

**What would change it.** A maintainer decision to put settings on the trait
would fold the replay into each engine instead. WP-04 added
`ActiveEngine::Phonetic`, and the refusal this entry described is gone.
---

## R-D24: The C ABI carries text and values, never ownership

**Decision.** `crates/avro-ffi` exposes an opaque `avro_engine *`, one
`avro_key_event` by value in, one `avro_edit` by value out, and a status code
from every call. The header is `crates/avro-ffi/c/avro.h`; the crate builds an
`rlib`, a `cdylib` and a `staticlib` from the same source.

**Nothing crosses that is not a value.** No `String`, no `Vec`, no trait
object, no callback. Text goes in as `*const u8` plus a length, so a shell with
its own string type (Swift, C#) passes what it has. Text comes back through a
caller-owned buffer with the full length reported, so a shell can grow and
retry, and `avro_edit` carries the replacement inline (`AVRO_INSERT_CAP` bytes)
because the edits are a few glyphs and an allocation per keystroke is a cost
the Windows hook cannot pay. An edit that does not fit is reported as an empty
edit with `AVRO_STATUS_EDIT_OVERFLOW`: half a word is worse than none.

**The library does no I/O.** The layout document and the ANSI mapping file
arrive as bytes; the shell reads the file. That keeps `avro-core` I/O-free and
keeps the mapping files (private, R-D21) out of the library's search path.

**A panic is a status.** Every entry point runs inside `catch_unwind`, and the
only payloads that are re-raised are `bad_alloc`/`unwind_abort`, where the
process cannot continue safely. A host that gets `AVRO_STATUS_PANIC` may keep
running; a crash in a text service takes the user's editor with it.

**The version is explicit.** `avro_abi_version()` returns 3, and
`avro_settings` and `avro_suggestion_options` carry `size` and `abi_version`,
so a shell built against a newer header finds out before it writes a struct
the library does not understand. Version 1 was the probe alone, which is why
the first real shape is 2 and not 1; version 3 added the candidate list, which
is the same rule applied again: options in by value, a count and a selected
index out, and each candidate copied into a caller buffer that the shell owns.

**The test is C.** `c/tests/smoke.c` includes only the header and calls only
exported symbols; `build.rs` compiles it with `cc` and the `c-smoke` feature
links it into the library, where a Rust test reaches it through
`avro_ffi::c_smoke`. Nothing in Rust would notice a header field declared in
the wrong order; this does. CI turns the feature on for all three platforms; a
machine without a C toolchain skips it with a warning rather than failing.

**What would change it.** An edit longer than `AVRO_INSERT_CAP`, which would
make the buffer an out-parameter with a length handshake; a shell that wants to
read settings while another thread types, which would put the handle behind a
lock; or an ABI that must grow a function, which is a version bump with a
documented migration rather than a silent extra export.
---

## R-D25: The phonetic engine is a grammar over the typed keys, and its corpus is not parity evidence

**Decision.** `avrophonetic*` routes to `PhoneticEngine`
(`crates/avro-core/src/phonetic_engine.rs`), which holds the keys typed since
the word began, asks `avro-phonetic` what they spell, and sends the difference
between the previous and the new rendering as one `Edit` per key. That is the
char-based path of `TE2BCharBased`: `AddStr` + `ParseAndSendNow`, with
`ProcessSpace`, `ProcessEnter` and `DoBackspace` around it.

**What it does not port.** `ParseAndSend` is a dictionary search: a regex over
a shipped dictionary, a candidate list, an abbreviation table, a learned
choice store (`CandidateDict`), and `FAutoCorrect` deciding which keys a rage
rewrites. Those are shell behaviour — a preview window with a list the user
picks from — and the grammar underneath is the same. `avro_dict` exists for
the shell that wants them; a head-less engine has nothing to show, so it types
what the grammar says.

**The trailing reph is state, not history.** `DoBackspace` keeps
`PrevBanglaT`, `NewBanglaText` and `CommittedBanglaT` in step so a backspace at
the start of a word can take a reph off the word before it. The engine carries
the same three strings: the word on screen, the word the grammar makes of the
keys, and the last 500 characters that were committed. Without the third,
backspace one word back erases the wrong amount.

**The corpus proves regression, not parity.** `oracle/AvroOracle.exe` loads the Delphi build's own
layout document and drives `TGenericLayoutModern`/`TGenericLayoutOld`; the
phonetic engine is `TE2BCharBased`, reached through the main form and the
preview window, and the harness has no mode for it. So every case in
`tests/corpus-phonetic/` is `"source": "hand"` and runs without
`--compare delphi` (there is nothing to compare), and a unit test in
`avro-cli` replays the directory so it is still executed. Under R-D5 a hand case
cannot close a parity row, and `docs/PARITY.md` says so at the row it is listed
against. What the corpus does buy is a pin: a grammar table bump in `rupantor`,
or a stray state fixup, fails a test instead of being noticed by a user.

**ANSI output is the Bijoy table.** With `OutputIsBijoy = 'YES'` the Pascal
converts the whole word with `TUnicodeToBijoy2000` and diffs the converted
strings, so the erase counts are Bijoy bytes, not Unicode units. The engine
does the same through `avro_ansi::to_ansi`, and keeps the converted word next
to the logical one so a diff is always between two renders of the same word.

**Evidence.** `crates/avro-core/src/phonetic_engine.rs` (the engine and its
unit tests), `crates/avro-core/src/session.rs` (`ActiveEngine::Phonetic`),
`crates/avro-cli/src/corpus.rs` (a phonetic case needs no fixture),
`tests/corpus-phonetic/avro-phonetic.unicode.jsonl`, `docs/PARITY.md`.

**What would change it.** A phonetic mode on the oracle, which would let the
corpus carry `delphi` cases and the parity rows close; or a decision to port
the candidate search into `avro-core`, which would need the dictionary as a
loaded value rather than a path and would make the engine stateful in a way
the edit-per-key contract can still express.

---

## R-D26: The candidate list is built on demand, in `riti`'s order

**Decision.** `avro_core::suggestion` turns the keys typed since the word
began into a [`Suggestion`]: an ordered list of [`Candidate`]s and one
selection. `PhoneticEngine::suggestion` and `Session::suggestion` expose it;
a fixed layout answers `None`, because its table already decides what a key
types.

The order is `riti`'s (OpenBangla, MPL-2.0), the library Bongo and
OpenBangla Keyboard share: an autocorrect entry first, then dictionary words
by their edit distance to the transliteration, then the transliteration
itself, then the literal ASCII when the shell asked for English. The data is
`upodesh`'s FST, already a dependency of \(avro_dict), so a key path loads no
file.

**Why `riti` and not the Delphi candidate code.** The Pascal's
`PhoneticMode` window ranked by its own regex search over a 30 MB dictionary
and a learned store. `riti` is the same behaviour written for the IMEs this
project is meant to sit beside, and its ranking (distance from the
transliteration) is what makes a candidate window feel right. Reusing the
model rather than the Pascal's state machine keeps the engine pure: the keys
are already in the engine, and a list is a function of them.

**What stays in the shell.** The autocorrect table, the learned picks and
persistence. They arrive as `&BTreeMap` values in `SuggestionOptions`, so
`avro-core` still does no I/O and a test can pin a pick without a temporary
file. `phonetic_first` is a display choice (Bongo's default) and moves the
transliteration after ranking, not by scoring it differently.

**Not here yet.** Emoji (needs the cheat-sheet data), suffix expansion
(`riti`'s 30 MB table), and ANSI rendering of candidates. The last is
`Edit`'s job: a shell commits `Candidate::text` as a word and the engine
converts it.

**Evidence.** `crates/avro-core/src/suggestion.rs` (the list and its unit
tests), `crates/avro-core/src/phonetic_engine.rs`
(`a_typed_word_offers_a_candidate_list`),
`crates/avro-core/tests/session_facade.rs` (the phonetic session suggests, a
fixed one does not).

**What would change it.** A shell that needs candidates for fixed layouts
(the Delphi converter had none, but a future emoji picker might), or a
decision to ship the learned dictionary inside `avro-core`, which would need
the core to accept a store it must not own.

## R-D27: Emoji candidates come from `emojicon`, riti's own data crate

**Decision.** `avro-dict` exposes three lookups from `emojicon` 0.5 (MIT,
OpenBangla): `emoji_for_emoticon` (`:)` → 😃), `emoji_by_name` (`smile` →
😀, 😄) and `emoji_by_bengali` (`হাসি` → ☺️, 😀, …). The candidate list uses
them in `riti`'s order: the whole typed term as an emoticon, otherwise the
roman word as a GitHub shortcode, otherwise the Bengali names of the
dictionary words already offered.

**Why.** `riti` is the engine inside OpenBangla Keyboard and Bongo, and it
gets emoji from this crate rather than carrying a table of its own. Reusing
it keeps the emoji a user sees here identical to the ones the shipped
keyboards show, including the Bengali names, and its tables are compiled in,
so the lookups stay on the key path without I/O. MIT is on the allow-list in
`deny.toml`.

**What it binds.** `SuggestionOptions::include_emoji` is on by default (Bongo's
window shows emoji; an ANSI-mode shell draws no window at all). The C
spelling is inverted to `avro_suggestion_options::no_emoji` so that a zeroed
struct asks for the default rather than silently turning them off. Emoji are
one more `Origin`, ordered after the dictionary and before the
transliteration.

**Deviations from `riti` worth naming.** `riti` ranks every candidate in one
`u8` space where an exact dictionary word (distance 0) can beat an emoji
(rank 1) and an emoji can beat a fuzzy dictionary word (rank ≥ 10). This
list orders by origin first, so every dictionary word comes before every
emoji; the transliteration and the letters are unaffected.
`riti` also pushes the typed term beside an emoticon as a last-ranked
suggestion and marks it as already added; here it appears as an
`Origin::English` candidate, which is the same slot at the end of the list.

**Evidence.** `avro-dict` unit tests for all three lookups; `suggestion.rs`
tests for an emoticon, a shortcode, a Bengali name and the off switch; the C
smoke test types `:)` through the ABI.

**What would change it.** A shell that needs emoji outside the candidate
list (a picker, a full emoji panel), which would want the crate's `internal`
tables; or a user-level emoji table, which is shell data and would arrive
the way `picks` does.

## R-D28: Suffix expansion uses `riti`'s table and join rules

**Decision.** `crates/avro-dict/data/suffix.json` is `riti`'s table
(MPL-2.0, 737 roman endings), copied unchanged and parsed once.
`avro_dict::split_suffixes` returns the base and the Bengali ending for each
roman ending the typed word ends with, longest first. `suggestion.rs` offers
the dictionary's base words with that ending attached, joining with `riti`'s
three rules: a vowel before a kar takes a that-bearer (`কথা` + `ের` →
`কথায়ের`), a final `ৎ` becomes `ত`, and a final `ং` becomes `ঙ`. The
expansion runs only when the whole typed string is not itself a dictionary
word: `bhalo` is a word, while `shadhinotagulo` is not.

**Why.** A suggestion window that only knows words cannot answer a plural or
a case ending, and Bongo's window does: typing `shadhinotagulo` offers
`স্বাধীনতাগুলো` even though the transliteration spells `শাধিনতাগুলো`.
`riti` is where the ending list comes from and MPL-2.0 is this repository's
licence, so the data moves with attribution rather than being re-invented.

**What it binds.** `avro_dict` is allowed one data file next to the compiled
tables; it is read with `include_str!`, so there is still no I/O. Ranking is
the dictionary's: distance from the transliteration, not `riti`'s inherited
base rank.

**Deviations from `riti` worth naming.** `riti` builds the ending from the
per-keystroke cache, so a base only contributes if the user's typing passed
through that exact prefix; this builds it from the full typed string, which
is the same in practice and answers a pasted word too. It also reuses the
base's rank for the joined word; here the joined word is rescored, because
the transliteration of `kothagulo` is not the transliteration of `kotha`.
Finally, `riti` slices bytes when looking for endings, which is only safe
because the typed term is ASCII; the splitter here is suffix-based.

**Evidence.** `avro-dict` tests for the split and the table; `suggestion.rs`
tests for `shadhinotagulo` and all four join rules.

**What would change it.** A user-editable ending table belongs to the shell
the way `picks` does; a table that needs more than a verbatim append would
mean porting `riti`'s `add_suffix_to_suggestions` more literally.

## R-D29: The JSON layout schema is the only layout format

**Decision.** `avro_layout::load_json` reads the workspace's layout documents: a
JSON object with `schema` (1), `version` (5), `id`, optional `name` and `styles`,
and `keys`. The retired Delphi XML document has no reader. A key name is the
legacy layout slot
(`Key_A_Normal`, `Key_ShiftAltGr`, `Num0`), exactly what
[`keymap::legacy_name`] writes, and its value is the literal text the slot
types. `name` defaults to `id`, and `styles` defaults to both fixed-layout
styles. Unknown fields, unknown key names, an empty `id`, and a wrong `schema`
or `version` are errors; the semantic ones name the field
(`keys.Key_F13_Normal:`, `styles[1]:`, `schema:`) and serde's errors keep
their line and column.

**Why.** The XML reader had to decode HTML entities, skip two 2 MB preview
images and take the layout id from the display name. JSON drops the images and
the entity layer, and carries the id explicitly, which is what the rest of the
code already expects (`LayoutId::new("avro-jatiyo")` is not a display name).
The key names stay the legacy ones because they are the slots the engine keys
on: `Layout::insert_legacy_key` is the validated path into the map, and
`legacy_name` already produces them for the oracle importer. A parallel
`vk`/suffix spelling would be a second grammar for the same slots, with no
behaviour to gain.

**What it binds.** The seven shipped layouts are JSON fixtures under
`tests/fixtures/`, and `crates/avro-layout` loads all seven. The format has no
entity decoding: `&` is written `&`, not `&amp;`. There are no preview images;
those belonged to the app, not the engine.

**Deviations from the plan worth naming.** The plan calls this schema
“Appendix B”; that appendix is not in the repository, so the schema this module
documents is the one implemented here. It refuses a key name this build does not
model, because a typo in a key name types nothing.

**Evidence.** `crates/avro-layout/src/json.rs` (the loader and its error tests);
the seven-fixture test in the same file; `tests/fixtures/*.layout.json`.

**What would change it.** A user-editable layout format would want a smaller
required set and probably a separate `id`-only document for aliases.

## R-D30: The TSF shell plans keys and ranges before it touches COM

**Decision.** The two translations a TSF service must get right are pure
functions in `avro-tsf`, on every target:

* `key::event` takes the Win32 virtual key, the character `ToUnicodeEx`
  produced, a `KeyboardState` and the phase, and returns a `KeyEvent`. A
  control character is dropped (`ch = None`) so Enter and Backspace reach the
  engine through their virtual key; a dead key arrives as `None`, because the
  accent belongs to the host keyboard.
* `plan::plan` takes an `Edit` and the number of UTF-16 units in the open
  composition, and returns the erase count, the insert, one of
  `CompositionAction::{None, Start, Update, End}`, and whether the key still
  goes to the host. The erase count is copied, never recomputed.
  Erasing past the composition is `PlanError::EraseOutsideComposition`, not a
  silent clamp. A composition starts only when there is text to show; an edit
  that neither composes nor commits ends an open composition while the key
  passes to the host.

**Why.** WP-07's COM layer cannot run without a desktop and a manual checklist,
but the decisions above are the ones that delete a user's text when they are
wrong. Keeping them in functions that the workspace tests reach on every target
means those rules are checked before the first `unsafe` block exists. TSF
ranges are measured in UTF-16 units, exactly like `Edit::erase`, so a shell that
recomputed the count would be introducing a second unit system. Erroring beats
clamping: an erase beyond the composition means the range would leave the
composition and take committed text with it.

**What it binds.** The key event the COM callback builds is the one
`key::event` returns; the callback does not add a character or a modifier of
its own. The COM layer applies exactly the range operations `plan::plan`
returns and does not infer a composition state from the flags again. The tests
cover a surrogate pair (an emoji is two units), a commit that still passes the
key, a swallowed key with no text, and a no-op that ends a composition while
letting the host handle the key. The modules use no `windows` crate yet, so
they compile on all five targets and the existing gate exercises them.

**What would change it.** A TSF host that refuses an empty composition would
turn the `Start`-only-with-text rule into "never start without text, and tell
the caller"; an engine that legitimately erases committed text would replace
the error with an explicit `committed` count in `plan::plan`, not a clamp. The
manual checklist (typing in Notepad, Word and a browser, focus loss, 32- and
64-bit hosts) is still required before the shell can claim WP-07.

**Evidence.** `crates/avro-tsf/src/key.rs` and `crates/avro-tsf/src/plan.rs`
with their tests; `docs/DECISIONS.md` R-D24 (the C ABI) for the engine-side
contract.

## R-D31: The TSF shell is a thin, per-apartment COM adapter around the engine

**Decision.** `avro-tsf` ships a real Windows TSF text service next to the pure
planners of R-D30. The shell keeps no text of its own and makes no input
decision:

* `TextService` implements `ITfTextInputProcessorEx`; activation advises one
  key sink, one thread manager sink and one focus sink, and publishes the
  `KEYBOARD_OPENCLOSE` / `KEYBOARD_DISABLED` compartments so
  the language bar and the shell agree that an IME is running. `ActivateEx`
  receives `TF_TMF_IMMERSIVEMODE` as "read only" and marks the profile
  disabled there instead of touching a secure desktop.
* `EventSink::OnKeyDown` builds one `KeyEvent` (`GetKeyboardState`, then
  `ToUnicodeEx` with `GetKeyboardLayout(0)`), asks the `Session` for one
  `Edit`, and hands it to `plan::plan`. The synchronous `ITfEditSession` applies
  exactly that plan: shift the range, `SetText`, start/end the composition,
  move the caret. No callback writes text the planner did not return.
* Shortcuts never reach `ToUnicodeEx`. The one exception is Ctrl+Backspace,
  which removes the word in progress while a composition is open and otherwise
  goes back to the host. A dead key is translated, its pending accent is
  discarded and pressed again, so the host's own dead-key state is unchanged.
* Every interface held across callbacks is wrapped in `Apartment<T>`, which is
  `Send + Sync` because TSF delivers activation, key and focus callbacks and
  synchronous edit sessions on the apartment thread that advised the sinks.
* Registration prefers `HKEY_LOCAL_MACHINE` and falls back to
  `HKEY_CURRENT_USER` when the process is not elevated. Both paths write the
  class key with `ThreadingModel=Apartment` and the
  `Category\Category` / `Category\Item` trees in the braced form the
  framework itself writes, then call `ITfCategoryMgr::RegisterCategory`,
  `ITfInputProcessorProfileMgr::RegisterProfile` and
  `ITfInputProcessorProfiles::EnableLanguageProfile` so a running text
  framework sees the profile without a sign-in. The language-profile key is
  left to `RegisterProfile`: a hand-written copy would be a second source of
  truth for the same cache. Removal deletes the `TIP` and class trees first
  and only then unregisters the profile and the class, because
  `ITfInputProcessorProfiles::Unregister` rewrites the `TIP` tree it still
  believes in.

**Why.** TSF is a COM contract with strict threading and lifetime rules, and
the failure that matters is a service that swallows a key it cannot handle or
writes a range it did not plan. Keeping every decision in the tested planners
and every COM call in one adapter means a bug is either in a pure function or
in a single callback. The machine hive is where Windows looks when the user
adds a keyboard, so a per-user registration alone cannot be listed in
Settings; the script therefore elevates once while the code stays identical
for both hives. Calling the category and profile managers as well as writing
keys covers a running system and a fresh sign-in.

**Per-context state (2026-12-02).** The service no longer keeps one global
engine session or composition. Each `ITfContext` owns its own `Session`,
composition and tracked UTF-16 length, keyed by the COM context identity. An
edit session resolves the range from the context that requested it, so a Word
header and body cannot erase or replace one another's text. The engine
candidate is committed only after the synchronous edit request succeeds; a
failed request resets only that context. `EndComposition` is re-entrant safe:
its sink does not wait for a state lock already held by the edit session.

Every punctuation and symbol key is claimed in Bengali mode (both key-down and
key-up stay consumed), so the host never sees the raw physical key. Ordinary
punctuation finishes the pending phonetic word in one TSF edit session: the
range keeps its run formatting, is tagged with `GUID_PROP_LANGID` (`0x0845`),
and ends with `EndComposition`. A canonical sequence keeps the composition open
while it can still grow: `.` -> `।`, `..` -> `॥`, `...` -> `.`,
`,,`/`,.`/`,..` -> hasanta forms, a colon run -> repeated visargas, and a
backtick turns the final visarga into an ASCII colon.

MS Word's TSF host classifies neutral ASCII symbols (`@`, `;`, `?`, ...) as
Latin when they arrive through `ITfRange::SetText` or
`ITfInsertAtSelection`, even when the range already carries the Bengali
language property: it splits the symbol into a separate run without `<w:cs/>`,
reports language 1033, applies the Latin font, and shows `Language English
(United States)`. The service therefore commits the displayed phonetic word
through the tagged TSF range, ends the composition, and delivers the neutral
ASCII symbol as a synthetic Unicode key event. Word's own typing path applies
the active Bangla (Bangladesh) profile, so the symbol joins the same complex
script run with language 2117 and the complex font. Standalone neutral ASCII
symbols outside a word use the same key-event path, and fixed layouts use it
for every neutral ASCII punctuation or symbol they output. Non-ASCII symbols
and canonical sequences still use a short transient composition anchored to
the nearest non-ASCII context.

The special-sequence output itself belongs to the grammar overlay in
`avro-phonetic`; the Windows shell owns only the physical-key boundary and
the composition lifetime. There is no internal Bengali/English mode.
Windows' selected TSF profile is the only input-language switch:
`Ctrl+Alt+B` is not preserved or claimed, so it follows the normal
Windows/application shortcut path.

The shell also verifies the live TSF keyboard profile before claiming a key.
This prevents a stale key sink from typing Bengali after Win+Space has
selected the US keyboard. Space is committed and inserted in the shell's edit
range because not every host synthesizes it after the key sink returns.
Committed text remains host-owned: Backspace is claimed only while a
composition is open, so deleting earlier words uses the host's normal range
behaviour instead of an engine-side guess.

A delete-only range plan is still a replacement. The shell applies an empty
UTF-16 string to the erased range instead of skipping `SetText`; otherwise the
engine and tracked composition length advance while the visible Word or
Chromium text stays behind, making several Backspace presses necessary and
letting deleted text return during the next edit. When the last composition
unit is deleted, the shell ends the empty composition so the next text key
starts a fresh one. These rules follow
`docs/superpowers/specs/2026-12-02-tsf-per-context-composition-design.md`.

**What it binds.** `crates/avro-tsf/scripts/install.ps1` is the supported
installation: it builds both architectures, copies the DLLs into `System32` and
`SysWOW64`, registers them, and adds the profile to the Bengali (Bangladesh)
keyboard list. `DllCanUnloadNow` always returns `S_FALSE`, because unloading a
TSF DLL that a document still references is the failure that answer exists to
prevent. The service claims `GUID_TFCAT_TIP_KEYBOARD` and the capability
categories it honours, but not `GUID_TFCAT_TIPCAP_SECUREMODE`, because it does
nothing on a secure desktop. The manual checklist in
`crates/avro-tsf/README.md` is still the gate for WP-07: the workspace tests
reach the planners and the platform helpers, not a live text framework.
  Activation is explicit: `cargo run -p avro-tsf --example activate` queries
  the registered profile, marks it for the current desktop with
  `TF_PROFILETYPE_INPUTPROCESSOR`, `TF_IPPMF_FORSESSION` and
  `TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE`, and then changes the current
  language to Bengali (`bn-BD`). The service does not claim
  `GUID_TFCAT_TIPCAP_COMLESS`: it is created through COM and cannot honour
  that capability. The user can still choose the profile with `Win+Space` or
  the input indicator, and the manual checklist, not the example, decides
  whether the shell works.

**Profile lifecycle optimization (2026-12-24).** The per-user profile helper
(`crates/avro-ui/src/tsf_lifecycle.rs`) follows the Keyman layout notes:

* `RegisterProfile` writes `HKLM` and is idempotent, so it runs only while the
  profile is missing from TSF enumeration and not already registered by this
  process. It registers the profile disabled and enables it per user with
  `EnableLanguageProfile` and `InstallLayoutOrTip`, because the notes warn that
  `bEnabledByDefault` shows a profile in the language switch without installing
  it in Language Preferences.
* `InstallLayoutOrTip` rewrites the whole user language list, so the module
  caches each tip's last known language-list state per process and skips the
  call when the entry already matches. A fresh process starts unknown, so the
  first reconcile still repairs what a crash left behind; the Top Bar's state
  broadcasts and every ANSI switch no longer rewrite the list.
* Reconciliation enumerates both languages once, reuses the profile manager,
  and sends `WM_SETTINGCHANGE` once per changed batch instead of once per
  profile.

**What would change it.** A host that delivers keys on a different thread would
replace `Apartment` with a marshalled queue; a candidate window would add its
interface to `TextService` and its category to `CATEGORIES`, the shape the
display attribute provider already has (R-D34). A Windows build that
accepts a per-user TIP in the input list would let the fallback skip the
elevation.

**Evidence.** `crates/avro-tsf/src/windows/{mod,service,registration}.rs`, the
platform tests in `crates/avro-tsf/src/windows/tests.rs`,
`crates/avro-tsf/README.md`, and the exact-Unicode special-sequence tests in
`crates/avro-phonetic/src/lib.rs` and
`crates/avro-core/src/phonetic_engine.rs`.

## R-D32: The Bengali profile uses the Windows icon, and Avro is its default

**Decision.** The Avro TSF profile is registered without an external icon
file. `RegisterProfile` receives an empty icon path and the sentinel icon
index, so the Windows language flyout uses its built-in Bengali `বর্ণ`
indicator. Registration also calls
`ITfInputProcessorProfiles::SetDefaultLanguageProfile` for `bn-BD`, making
Avro the persisted default profile for that language.

**Why.** `RegisterProfile` treats its icon argument as an icon file and its
index as an entry in that file. An external 16×16 frame was rendered much
smaller than the native Bengali indicator used by BornoTSF. Leaving the icon
path empty lets Windows choose the same built-in artwork and frame size for
Avro without copying another IME's resource or adding a resource compiler to
the build.

BornoTSF registers several profiles under the same Bengali language. Windows
therefore remembers whichever Bengali profile was active, which could leave
BornoTSF selected when the user returned from English. Setting the language's
default profile makes the normal English-to-Bengali transition return to Avro
without taking over Windows' profile selection.

**What it binds.** The installer no longer copies an `.ico`; install and
uninstall both remove a stale `avro_tsf.ico` left by an earlier installation.
An elevated registration removes stale `IconFile` and `IconIndex` values from
the Avro profile key in both hives, because Windows does not replace them
when an empty icon path is registered. An unelevated fallback registration
leaves the machine values for the next elevated installation instead of
failing on access denied. Setting the default does not disable,
unregister or modify BornoTSF: other installed IMEs remain enabled and the
user may select them manually. The live key sink still accepts a key only
while Avro is the active profile, so a manually selected BornoTSF profile
remains authoritative. Windows records a manually selected profile as the
current language default; selecting BornoTSF therefore changes that default,
and selecting Avro again restores Avro as the default.

**What would change it.** A product that needs its own wordmark could embed
an icon resource in the DLL and pass a resource index, but that would change
the native Windows language-flyout appearance. A product decision to make
Avro the only Bengali IME would disable the other registered profiles, but
that is deliberately outside this decision.

**Evidence.** `crates/avro-tsf/src/windows/registration.rs`,
`crates/avro-tsf/scripts/install.ps1`, and the default-profile diagnostic in
`crates/avro-tsf/examples/activate.rs`.





## R-D33: A composition ends before the host sees a shortcut or a navigation key

**Decision.** An open composition is closed on a boundary key, and the key
itself is classified by what the host is about to do with it. The
classification lives in `key::composition_boundary` and is separate from
`key::wants_key`, which only says whether the shell may type at all.

* `CommitAndPass`: `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Left`, `Right`,
  `Home`, `End`, `Delete` and `Tab`. The shell commits the word in progress,
  takes the key, and sends it back once the host has processed the end of the
  composition, so the application acts on committed text.
* `Cancel`: `Ctrl+Z` and `Ctrl+Backspace`. The shell removes the visible
  composition, resets the engine buffer, ends the composition and consumes
  the key, so the application cannot undo or delete text the composition has
  already removed.
* Space is not a boundary key. The shell commits the word and writes the
  space itself, right after the word, and consumes the key.

The commit runs in `OnTestKeyDown`, inside one synchronous
(`TF_ES_SYNC | TF_ES_READWRITE`) edit session, and the callback returns
`TRUE`: the shell takes the key and sends it back once the host has
processed the end of the composition (`arm_replay`, `send_key`). The copy is
a synthesized key press carrying the modifiers the original was pressed with,
and `replay_answer` recognises it in both key callbacks, so the original
event is consumed and the copy reaches the host exactly once. A key that
arrives within a few milliseconds of the commit is the original and is
consumed; a later one is the copy and is passed on. `OnKeyDown` keeps the
same classification as a fallback for a host that calls it directly. A cancel
returns `TRUE` as well, but nothing is sent back, because a key the host
also handles would undo or delete the text the composition has just cleared.
`OnKeyUp` and `OnTestKeyUp` claim a punctuation or symbol release while
Bengali mode is active, so the host cannot turn a release into raw text.

**Why.** The sequence has to be commit first, key second. A host that
receives `Ctrl+V` while a composition is still open pastes into the
composition, and the word in progress is then part of the pasted text. The
shell therefore closes the composition before the callback returns.

The commit also has to leave the caret after the committed text, because the
key the host handles next acts on that caret. The edit session sets the
selection to the end of the text the composition leaves behind.

Handing the key over in the same cycle is not enough. A host finishes the
composition end after the callback that ended it, and until then RichEdit
keeps its insertion point at the composition start. A `Ctrl+V`, `Tab`,
`Home` or `Delete` passed on in that cycle therefore acts at the start of
the word: the paste and the tab land in front of it, `Home` does not move,
`Delete` deletes nothing. Windows 11 Notepad does exactly that, and BornoTSF
is worse there: it leaves the composition open, so `Ctrl+V` replaces the
whole word with the pasted text. The shell holds the key for
`REPLAY_DELAY` (45 ms) and sends it once the host has caught up, which is
the point where the same host applies it the way it applies any committed
text. The copy presses the modifiers the original was pressed with; a
modifier that is still held is left alone, and one the user has already
released is pressed for the duration of the key so the shortcut does not turn
into plain text. If the focus moved to another window
in the meantime the key is dropped, because it would otherwise land in the
wrong document.

Space is the one key the shell keeps. The next letter usually follows within
the replay delay, so a space sent back could land after it; the shell writes
the space itself, immediately after the word, and consumes the key. BornoTSF
reaches the same document text by leaving the composition open so the space
joins the composition text and is committed with it.

Cancelling is not the same as committing. `Ctrl+Z` must remove the word in
progress and nothing else: the text committed before it must stay, which is
what the host's own undo would break.

**What it binds.** `crates/avro-tsf/src/key.rs` owns the classification and
its tests, `crates/avro-tsf/src/plan.rs` owns the plan that ends a
composition, and `crates/avro-tsf/src/windows/service.rs` owns the two
callbacks and the commit and cancel helpers. A focus change may only end a
composition in a context that still owns one: an edit session for a context
without a composition moves the host's selection and would disturb what the
host has selected. The manual checklist in `crates/avro-tsf/README.md` carries
the live cases, because the workspace tests reach the planners and not a live
text framework.

**What would change it.** A host that processes the composition end inside
the callback that ended it, and moves its caret while doing so, needs no
delay and could take the key directly. A host that refuses synthesized input
— a secure field, a game, a remote session — would never receive a boundary
key; the shell would have to act on its own there, which trades one host's
behaviour for the shell overriding every host's. Teaching the shell to paste,
indent or move the caret itself was rejected for the same reason: it would
have to reimplement clipboard formats, line breaking and selection.

**Evidence.** `crates/avro-tsf/src/key.rs`, `crates/avro-tsf/src/plan.rs`,
`crates/avro-tsf/src/windows/service.rs`, the live checks in
`crates/avro-tsf/README.md`, and the BornoTSF sources
(`composition/KeyEventSink.cpp`, `composition/KeyHandler.cpp`,
`composition/EndComposition.cpp`).

## R-D34: The word in progress carries a display attribute

**Decision.** While a composition is open the service writes
`GUID_PROP_ATTRIBUTE` on the composition range. The value is the atom
`ITfCategoryMgr::RegisterGUID` returns for the attribute GUID the service
provides through `ITfDisplayAttributeProvider` and lists under
`GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER`
(`crates/avro-tsf/src/windows/display.rs`). The attribute names uncommitted
input (`TF_ATTR_INPUT`) and draws a `TF_LS_DOT` line. Text, background and
line colour are left to the host (`TF_CT_NONE`), so the word keeps the font,
size and colour of the document and the underline follows the text colour in a
light and a dark theme. The value is cleared from the range before
`EndComposition`, so committed text keeps no underline.

**Where the style comes from.** A host asks the display attribute manager for
the attribute the value names; the manager asks the text service object for
`ITfDisplayAttributeProvider`, and the object answers with
`display::AttributeInfo`. The service therefore implements the provider on
`TextService` itself, registers the attribute GUID with `ITfCategoryMgr` at
activation and lists the class under `GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER` at
install time. That is the shape `windows-chewing-tsf` uses; its source notes
that the manager queries the text service object directly, whatever the
documented `CoCreateInstance` path says. The atom is written as the `VT_I4`
value a `TfGuidAtom` is.

**Measured in the host.** In Word the open word carries a dotted line under it,
and the line is gone once Space commits the word. In the Windows 11 Notepad
the word is drawn without a line. Earlier builds wrote the value only when
`ITfDisplayAttributeMgr::GetDisplayAttributeInfo` resolved it, and that call
answers `E_FAIL` on this machine for this attribute, for BornoTSF's and for
Microsoft's own input attribute, even while a host draws the line for another
service. The probe is therefore not a test of what a host can resolve, and
gating on it silently turned the style off everywhere; it is not used, and the
value is written whenever a composition is open.

Word was the last host to draw the style: a document created while the
Bengali method was already active kept a filled block over the composition, and
the dotted line appeared only after a language switch. The attribute was never
the problem. A host also reads the keyboard state the service publishes, and a
document created while `GUID_COMPARTMENT_KEYBOARD_OPENCLOSE` still held
"closed" keeps whatever placeholder the host picked at that moment. The service
did publish that compartment during activation, but as a `VT_BOOL` value; Word
answers `E_INVALIDARG` for that type, the error escaped `Activate` and the
framework was left with a service that had failed to activate. The flag is a
`VT_I4`, and with the type corrected the state reaches the host during
activation: Word draws the dotted line from the first word, both when it is
started with this method active and when the method is switched to later.
Refreshing `ITfDisplayAttributeMgr` from inside the service, re-activating the
profile and resolving the attribute on a worker thread were all tried first and
changed nothing, which is what pointed at the compartment instead: reading it
back showed the write failing.

`GUID_COMPARTMENT_KEYBOARD_DISABLED` answers `E_UNEXPECTED` in Word for a
`VT_I4` and `E_INVALIDARG` for a `VT_BOOL`. It only matters on a secure
desktop, so it is written best effort and a failure there no longer fails
activation, which is the state that costs a host the composition style.

**Why.** A composition shows the text but not whether it is committed; the
underline is that signal, and a host draws only the style the attribute names.
A dotted line is the look of the Windows input methods and of the reference
text service the user pointed at, and it survives the light and the dark theme
because the line takes the text colour. No reference code is copied: both
BornoTSF and `windows-chewing-tsf` are GPL-3.0, and this implementation is
written against the TSF contract they follow.

**What it binds.** The property must be written inside the edit session that
owns the composition, because both the range and the cookie are only valid
there, and it must be cleared before the composition ends: the range outlives
the composition as committed text, so a value left in place would keep the
underline under a committed word. The shell therefore marks the range after
each edit, clears it on the way out, and also clears it in
`OnCompositionTerminated` when a host ends the composition itself.

The category matters as much as the code. `ITfCategoryMgr` lists only
machine-wide registrations, so a per-user install never appears in the display
attribute category and a host cannot resolve the atom. The installer therefore
registers the class in that category and writes `Category` and `Item` for both
hives, and the service publishes the atom whenever it can. No provider probe
decides whether the value is written: the manager answers `E_FAIL` on this
machine even for providers whose hosts draw the line, so the value goes on the
range whenever a composition is open. A host that draws no display attribute
(the Windows 11 Notepad does not) shows the word without the line; the text is
unaffected.

**What would change it.** A host that resolves attributes without the category
manager would let the installer registration go; a user setting for the line
style would add a compartment and a second attribute.

**Evidence.** `crates/avro-tsf/src/windows/display.rs`,
`crates/avro-tsf/src/windows/service.rs` (`mark_composition`,
`unmark_composition`, the activate-time `RegisterGUID` and the provider
implementation), the provider and category code in
`crates/avro-tsf/src/windows/registration.rs`, the platform tests in
`crates/avro-tsf/src/windows/tests.rs`, and the manual checklist in
`crates/avro-tsf/README.md` for the live hosts.

---

## R-D35: The candidate window is a non-activating popup under the caret

**Decision.** While a composition is open and `Session::suggestion` returns more
than one candidate, the service shows that list in a popup window of its own
class (`crates/avro-tsf/src/windows/candidates.rs`). Up and Down move the
highlight and wrap at both ends, Enter commits the highlighted word and hands
the key back to the host once the composition has ended, so a chat window sends
the message, a click on a row commits that row, and Escape cancels the
composition without committing.
Space commits the plain transliteration, because this record left the shell
without an autocorrect table and without a picks file: the engine's
`Origin::AutoCorrect` and `picks` inputs stayed unused until R-D36 supplied
both. The list hides on
every commit, on Escape and on thread focus loss. `OnCompositionTerminated`
and `OnPopContext` what a host ends for one context hide the card only when
that context is the one the card is showing: Word raises both notifications for
contexts the user is not typing in, and an unconditional hide made the list
vanish in the middle of a word. A keystroke whose caret probe fails keeps the
anchor the card already has, and the 200 ms timer shows the card again if
something hid the window under it.

**Why.** The reference text service shows the words the dictionary has for the
typed keys under the composition, and the user asked for that behaviour in
every application, not only in a window this shell draws. The list is the
engine's answer, ranked by distance from the transliteration over `upodesh`'s
words, so the ranking stays testable in `avro-core` and the window only draws
it.

**Where the caret comes from.** `ITfContextView::GetTextExt` inside a
`TF_ES_READ | TF_ES_SYNC` edit session is the contract and stays the fallback.
A synchronous edit session costs a host like Word tens of milliseconds, which
is too much on every key, so the window manager's caret (`GetGUIThreadInfo` +
`MapWindowPoints`) is asked first; a WPF text box draws no caret window and
takes the session path. The anchor is re-probed on every keystroke and by a
200 ms `WM_TIMER`, so the list follows the caret while the word grows and stays
under it when the document scrolls.

**What it binds.** The popup is `WS_POPUP` with `WS_EX_TOOLWINDOW |
WS_EX_NOACTIVATE | WS_EX_TOPMOST` and answers `WM_MOUSEACTIVATE` with
`MA_NOACTIVATE`, so it never takes focus: keys keep reaching the host through
the key sink, and the click that picks a row is read from the popup's own
window procedure. The window owns no COM pointer of its own; the service keeps
the context handle, and the candidate list is copied out of the session before
the window is asked to draw. `Escape` is claimed in `OnKeyDown` only: it is not
in `key::composition_boundary`, because a host may keep the key for itself, and
a WPF text box does exactly that, which is why there the list waits for a
boundary key (the README checklist records the host difference).

**The wheel belongs to the card under it.** Windows sends `WM_MOUSEWHEEL` to
the focus window, and a `WS_EX_NOACTIVATE` popup is never the focus window, so
the popup's own message handler cannot see the wheel: Word scrolls the document
under the card instead, runs its layout and focus bookkeeping, and the list was
dismissed instead of paged. While the card is visible the shell therefore
installs a thread-local `WH_GETMESSAGE` hook (`SetWindowsHookExW(...,
GetCurrentThreadId())`) and removes it the moment the card hides or the service
deactivates, so a hidden card costs the message pump nothing. A
`WM_MOUSEWHEEL` whose cursor is inside the popup's rectangle is paged by the
card and then made into `WM_NULL`, so the host never scrolls or reflows under
it. A card with a single page leaves the wheel to the document. The page flip
only moves the card and the engine's list (`follow_card_selection`, a
`try_lock` and no COM): a page is not a choice, and Word refuses an edit
session from a message hook or a window procedure, so the composition keeps
the word it shows until Space, Enter or an arrow rewrites it.
The composition is never hidden by a layout change: the shell implements no
`ITfTextLayoutSink`, and the 200 ms timer re-probes the caret and re-shows the
card rather than dropping it.

**A notch is one page, and only the removing pass counts.** `GetMsgProc` is
called for `PeekMessage(PM_NOREMOVE)` as well as for the `GetMessage` /
`PeekMessage(PM_REMOVE)` that really takes the message off the queue, and the
peek hands the caller a copy while leaving the queue untouched (MSDN,
`GetMsgProc`, `wParam`). A hook that paged both passes stepped twice for one
physical notch: on a three-page list that is `1 -> 3` and `3 -> 1`, with the
page between never shown. The hook therefore acts only when
`wParam & PM_REMOVE` is set, and only that pass is neutralised, because that is
the copy the host is about to dispatch. `CandidateViewModel::on_wheel` is the
second half of the guarantee: it carries a fraction of a notch so a precision
touchpad still needs a whole one, then moves exactly one page per event and
drops whatever is left of the delta, so neither a driver that packs several
notches into one message nor a duplicated delivery can skip a page. The card
clamps at the first and last page instead of wrapping. The popup's own
`WM_MOUSEWHEEL` arm is gated on the hook being absent, so the hook and the
window procedure can never both page one notch.

**How a commit started from anywhere reaches the document.** A click arrives
in the popup's window procedure, and Word refuses a synchronous
`RequestEditSession` from there; the queued path
(`TF_ES_ASYNCDONTCARE | TF_ES_READWRITE`, which answers `TF_S_ASYNC`) is the
one that commits. The service tries the synchronous session first and falls
back to the queued one, so Notepad and a WinForms box keep the shorter path.
Keyboard and mouse commits are one edit (`CompositionAction::Commit`): the
units the word on screen occupies are replaced in the composition's own range
and the composition ends in the same session, so the host never sits between a
replacement and an end with its caret at the composition start, and Space
writes the space it would have typed into the same range. The erase count is
the *displayed* word's length, never the typed keys' preview: after an arrow
previewed `আমহাঁড়ি` the keys still spell `আমার`, and a four-unit erase left
`আমহ` in front of the row (`আমহআমহাঁড়ি`). The list itself is rebuilt from the
session on every key and the chosen row is kept when the rebuilt list holds the
same words, so a refresh cannot move the highlight back to the first row while
the user is choosing another one.

**Measured in the host.** Word (64-bit), the Windows 11 Notepad, a WPF text box
in a 64-bit and in a 32-bit PowerShell host, and a WinForms text box all show
the list directly under the caret; Up/Down wrap, Enter and a click commit the
highlighted word (a click in Word commits through the queued session), Enter
then reaches the host, Escape in Notepad and Word drops the word, and the popup
never takes the focus. Typing 27 keys in Word costs the same with the list as
without it, which is why the caret probe had to avoid the synchronous session.

**Evidence.** `crates/avro-tsf/src/windows/candidates.rs`, the candidate
helpers in `crates/avro-tsf/src/windows/service.rs`, the platform tests for
`stepped` and `place` in `crates/avro-tsf/src/windows/tests.rs`, and the manual
checklist in `crates/avro-tsf/README.md`.

---

## R-D36: The shell keeps the autocorrect table and the words the user picked

**Decision.** The service owns the two key-to-word tables the engine consumes
(`crates/avro-tsf/src/store.rs`). `%APPDATA%\Avro\autocorrect.json` is the user's
own table and is only read; `%APPDATA%\Avro\picks.json` is read at activation
and written when the user commits a candidate row. Both are JSON objects of
ASCII keys to Bengali words. `Store::word_for` answers the autocorrect entry
first and the last pick second, so a table entry always wins.
Space commits that word
instead of the transliteration, through the same update-then-end pair a
candidate commit uses; Enter through the key sink does the same, and `Tab` and
the navigation keys keep the transliteration.

> **Superseded in part by R-D39.** Space and Enter no longer commit the table
> word by themselves: an entry is offered in the candidate list — the row just
> after the word the composition shows — and is committed only when the user
> moves the highlight onto it. `Store::word_for` is still what feeds that row;
> `AUTOCORRECT_AUTO_PICK` is the one switch, and it is off. The two tables are
> still read, written and displayed exactly as this record describes.

**Why.** R-D26 left the tables with the shell and R-D35 shipped the candidate
window without them, so a pick was forgotten and no entry could replace the
plain word on Space. The Pascal Avro keeps its data in the same folder
(`%APPDATA%\Avro`), so an existing `autocorrect.json` is read as it is and the
user does not write the table twice.

**Why files and not a registry key.** The Pascal build stores them as files in
the profile, any editor can change an autocorrect table, and the format is the
JSON object the engine already reads as `BTreeMap<String, String>`. A missing
folder, a missing file and a file of the wrong shape each read as an empty
table: the tables can never stop the user from typing.

**What it binds.** The tables are read once per activation and never on the
typing path, where a keystroke only takes a read lock over memory. A pick is
written with the state lock released (`Arc<Store>` owns its own `RwLock`), and
only when the word differs from what the tables already give for those keys, so
choosing the same word twice writes nothing and an autocorrect entry is never
copied into the picks file. The write goes to `picks.json.tmp` and is renamed
over the target, so a crash cannot leave half a table behind. Both files are per
user and never machine-wide: `%APPDATA%` is the roaming profile the Pascal build
reads too.

**Why only Space and Enter.** They are the keys that finish a word. `Tab` and
the navigation keys end the composition without a word boundary in the engine,
and the punctuation boundary keeps its own text, so both keep the
transliteration rather than a table entry.

**Measured in the host.** In a WinForms text box (64-bit and through the 32-bit
host), Word and the Windows 11 Notepad: `bhalo` with the entry `{"bhalo":
"ভালো"}` offers `ভালো` on the second row and Space commits `ভাল` — the
transliteration the composition shows — while one Down then Space commits
`ভালো`; `amar` with `{"amar": "অ্যাম্বার"}` in the picks file opens on `আমার`
with `অ্যাম্বার` one row below, and Down + Enter commits `অ্যাম্বার` and
rewrites the pick; a word with no entry keeps its transliteration. Since R-D39
the rows are the same but none of them is pre-selected.

**Evidence.** `crates/avro-tsf/src/store.rs` and its tests,
`crates/avro-tsf/src/windows/service.rs` (`table_word`, `auto_pick_word`,
`chosen_space_word`, the pick after a candidate commit and the two-step commit
in `OnKeyDown`), `Session::preview` in `crates/avro-core/src/session.rs`, and
the manual checklist in `crates/avro-tsf/README.md`.


---

## R-D37: A second Bangla word list adds words and spellings `upodesh` misses

**Decision.** `avro_dict::suggest` searches two lists: `upodesh`'s shipped FST
and a compiled table, `crates/avro-dict/data/bangla-words.tsv`, built from the
Bangla dictionaries the user exported from another keyboard and from Avro
Phonetic's own autocorrect database (159,365 Bengali words) of the Delphi build,
which added 41,706 rows of everyday inflections such as `পুঁছেছিলেন` and
`জ্বলছিলাম`. A reachability test (below) passed 21,972 of them as they came;
the other 19,734 kept their word and were given the spelling that produces it
as their key, which brought 9,118 back, and the reph and conjunct rules of that
search brought 379 more. The table holds 263,500 rows. Each row is a roman key, a Bengali word and a weight. Both sides
of the comparison drop the `h` of `sh`, `bh`, `th` and `kh`, so `shadhinota`
typed in Avro Phonetic reaches the exported table's `sadhinota`.

The database contributes only words of three or more characters, in Bengali
script, that the table does not already hold, and only rows whose key is three
letters or longer: the `h`-less key of a loose cluster (`ভঁ` as `b`) is a
letter or two and the exact-key rule would put it at the head of that prefix
group. Each row must also be reachable: the key may only gain the `h` of `sh`,
`bh`, `th`, `kh` and `হ` and the upper-case retroflex letters, and one spelling
built that way must translate to the word, because otherwise no typist lands on
the row. The usual reason a row fails is the inherent `o` of the exporter's key:
`আবদ্ধতা` sat under `abddta` while the spelling that produces it is `aboddhta`.
Such a row is not dropped while a spelling can be found: the search then runs
from the word alone, and the spelling it finds is stored as the row's key
(`aboddhta` → `aboddta`), so the word answers to what a typist writes. That
search also writes the reph as `rr` or `r,,` and the hasanta of a conjunct as
`,,`, which is how Avro types `কর্ম` and `ক্ক`.
Avro's two `autodict*.dct` files in the same folder are its emoji autocorrect
tables, an emoticon and its emoji, so no line of them is a word.

**What it binds.** The table is `include_str!`-embedded, parsed once behind a
`OnceLock` like the shipped list, so the typing path still does no file I/O.
`avro-dict` returns the table's words best first (weight, then text) and appends
`upodesh`'s words; `avro-core`'s `suggest` sorts them with a **stable** sort by
distance to the transliteration, and a candidate carries the position it was
added in, which breaks a rank tie before the text does. The exported ranking
thus survives inside one distance instead of being replaced by alphabetical order: `bhalo` lists `ভালো` above `ভঅল`, and `kotha` lists `কথা` above `কটা`.

A prefix reads **every** row it can spell — one letter matches more than
twenty thousand, because dropping the `h` makes short keys broad — keeps the
best `KEEP_LIMIT` of them by rank and returns at most `WORD_LIMIT` words.
Reading the whole group is what makes `k` reach `কয়েক`, whose key `kyek` sits
near the end of the `k` group. An earlier version stopped after four thousand
rows in key order, which dropped those words, and sorted what it kept with the
text as the last comparison, which cost about 1.2 ms per keystroke; the
select-then-sort gives 0.14 ms for `a` and 0.39 ms for `k` on the same machine
(0.1 ms and 0.35 ms before the database rows arrived).

`avro-core` measures each word's distance to the transliteration once and then
sorts the pairs; a distance inside the sort's key function ran a thousand times
for a one-letter prefix and made the candidate list cost 0.9 ms instead of
0.2 ms. The first call in a process still pays the one-time load: about 60 ms
for the embedded word list (parse and sort) in three fresh processes with a warm
disk cache, about 140 ms with a cold one, and 5 ms for `upodesh`'s pattern
tables.

**Why.** `upodesh`'s list is small and its own keys are strict. `swadhinta` is
the `dhoni` key of `স্বাধীনতা`, which the typed `shadhinota` never reaches;
everyday inflections such as `আমার`, `তুমি` or `কথাগুলো` are absent from it.
The exported dictionaries hold both, with a frequency order, which is what a
candidate window needs to put the word the user meant on top.

**Evidence.** `crates/avro-dict/src/lib.rs` (`words`, `search_key`, `suggest`
and the tests `the_table_adds_the_words_the_shipped_list_lacks`,
`the_h_of_the_aspirated_letters_does_not_matter`,
`a_ranked_word_comes_before_an_unranked_one`), `crates/avro-core/src/suggestion.rs`
(`suggest`), the data format and the rebuild steps in
`crates/avro-dict/data/bangla-words.md`, and the build itself:
`crates/avro-dict/scripts/build-words.py` with
`crates/avro-core/examples/word_list_tool.rs`.

**Not taken.** The English word list and the sentence history from the same
export are unused: the list answers Bengali suggestions, and the shell has its
own autocorrect table (R-D36). The exported suffix and replacement tables are
unused too; `riti`'s suffix table already covers the endings (R-D28).

---

## R-D38: The candidate card is drawn once, in `avro-ui`, and every shell blits it

**Decision.** The candidate window is one renderer, `avro_ui::renderer`,
painted with `tiny-skia` (shapes) and `cosmic-text` (Bengali shaping) into a
premultiplied RGBA bitmap. A platform shell feeds it a
`CandidateViewModel`, a `ThemeMode` and a scale factor, and gets back the
bitmap, the card's size, its inset in the bitmap and the click regions. The
shell blits that bitmap onto a transparent, non-activating surface and
forwards mouse and key events back into the same view model. No shell draws a
row, a dot, a colour or a glyph of its own, and `avro-ui` names no platform
API at all.

**Why.** The card is the part of an IME a user compares across machines, and
three native implementations (a Win32 window, a GTK popup, a Cocoa panel)
would drift in width, spacing, colour and Bengali shaping within one release.
One renderer makes the pixels a property of this repository instead of a
property of the toolkit, and it makes the layout testable without a text
service: `cargo run -p avro-ui --example preview` writes the card to PNG on
any operating system, and the unit tests assert the width, the height, the
premultiplied alpha, the ink and the hit regions.

**The width is measured, never fixed.** `card_width` is the shaped width of
the widest word on the page plus the card's padding, the index column, the gap
and the right area, which reserves 26 px for the page rail only when the list
has more than one page. The rail is only 13 px wide, so a row reaches almost
the card's right edge: it starts at the 6 px left padding and ends just before
the dots, and no word runs under them. The number and the word that follows it
are 5 px apart, so the word starts right after its index instead of a column
away. It is clamped to 136–420 logical pixels, and a single
word wider than the widest card is cut with an ellipsis. A page of `আ` stays
compact; `বিশ্ববিদ্যালয়সমূহ` expands the card. The height is the visible row
count, so three suggestions are three rows.

**What it binds.** `avro-ui` must stay free of `windows`, `gtk`, `objc2`,
`cocoa` and every other platform crate (R-D7's rule, applied to the UI). A
shell that needs a different look changes the palette or the policy, not the
painting. `avro-tsf` is the first host: `windows/candidates.rs` creates a
`WS_EX_LAYERED | WS_EX_NOACTIVATE` popup, keeps a cached top-down 32-bit
`CreateDIBSection` that is rebuilt only when the bitmap's size changes, and
calls `UpdateLayeredWindow` with `ULW_ALPHA`. `avro-ibus`, `avro-fcitx5` and
`avro-macos` are expected to do the same with their own blit call.

**What would change it.** A platform whose compositor cannot take a
premultiplied RGBA bitmap, which would need a second output format in
`RenderedPopup` — not a second renderer.

**Evidence.** `crates/avro-ui/src/candidate_model.rs`,
`crates/avro-ui/src/renderer.rs`, `crates/avro-ui/examples/preview.rs`,
`crates/avro-tsf/src/windows/candidates.rs`.

---

## R-D39: The candidate list starts on the preedit, and nothing is picked for the user

**Decision.** The first candidate is always the word the composition under the
caret already shows — the phonetic engine's own preedit — and it is always the
one selected. `SuggestionOptions` can add rows in front of nothing:
`avro_core::suggestion::suggest` pins, in this order, the transliteration, the
raw keys as typed (R-D40), the autocorrect entry for those keys, and the word
the user picked for them last time. `Suggestion::selected` is `0`. The
autocorrect entry is offered,
never taken. A boundary key (`Space`, `Enter`) with no navigation commits the
composition unchanged plus the space the key types, which is what
`avro_tsf::windows::service::AUTOCORRECT_AUTO_PICK = false` and
`auto_pick_word` express at the shell. `CandidateViewModel::set_items` honours
the index it is handed instead of carrying a previously highlighted word into a
new list.

**Why.** The popup and the document disagreed about the word the user was about
to commit. Typing `am` left a highlight somewhere, `amar` produced a new list,
and the highlight was restored onto whichever row still spelled the old word —
so the card showed `2 আমারই` under a composition that read `আমার`, and the
first row `আমার` sat there unhighlighted. `Suggestion::selected` could also
arrive non-zero from `picks.json`, a file written by an earlier session, which
looks exactly like the window choosing a row the user never chose. Separately,
`Space` committed the autocorrect table's word instead of what the user had
typed: pressing the key every typist presses without reading the list rewrote
the word under the caret, and no second press took it back.

**What it binds.** `selected` is not a preference and not a remembered state; it
is the first row. A shell that wants a row off the first row asks for it by
index — an arrow key, a wheel notch, a page dot or a click each do exactly
that, which is how `ArrowDown` + `Space` still commits the autocorrect entry.
`phonetic_first` is retained in `SuggestionOptions` for the `avro-ffi` C ABI but
no longer changes anything: the pin is the built-in order. `avro-tsf` keeps
both tables wired in — `autocorrect: Some(tables.autocorrect())` and
`picks: Some(tables.picks())` — so the rows exist; only their selection and
their use by a boundary key changed. Turning `AUTOCORRECT_AUTO_PICK` on restores
the old auto-pick for a build that wants it, and it is the single place that
decision is made.

**What would change it.** A settings surface that lets the user ask for
auto-pick: it would flip `AUTOCORRECT_AUTO_PICK` and would still have to keep
the composition and the highlight in agreement.

**Evidence.** `crates/avro-core/src/suggestion.rs` (`pin`, `suggest`, the
`the_first_candidate_is_the_preedit_the_engine_shows` and
`an_autocorrect_entry_is_offered_after_the_typed_word` tests),
`crates/avro-ui/src/candidate_model.rs` (`set_items`, the
`a_new_list_starts_where_the_caller_asks_and_never_on_a_stale_slot` test),
`crates/avro-tsf/src/windows/service.rs` (`AUTOCORRECT_AUTO_PICK`,
`auto_pick_word`, `chosen_space_word`), and the typing tests in
`crates/avro-tsf/src/windows/tests.rs`.

---

## R-D40: In phonetic mode the raw keys are the second candidate

**Decision.** While a phonetic composition is open, the second row of the
candidate card is the buffer exactly as typed — `a`, `ami`, `Avro`, `CPU`, `:)`
— with its own case and punctuation. `SuggestionOptions::include_english` asks
for it, `avro_core::suggestion::suggest` pins it at index 1 right after the
preedit, and `avro-tsf` always passes `include_english: true`. The row is moved
out of the ranked list rather than copied, so it appears exactly once however
many dictionary words the prefix spells; if it is identical to the first row it
is not repeated. Autocorrect and remembered picks now start at index 2.

**Why.** `Origin::English` sorts last — `AutoCorrect`, `Dictionary`, `Emoji`,
`Phonetic`, `English` — so the raw keys were the very last row. For `ami` they
survived at page six; for `a`, whose prefix spells forty dictionary words, the
`limit` cut removed them entirely, so the user could not reach English at all.
Worse, the row's position depended on how many dictionary words a prefix
happened to match, which is not something a user can predict. A fixed position
makes "type it, press Down, press Space" work for every prefix.

**What it binds.** Only the phonetic engine has a candidate list:
`Session::suggestion` answers `None` for `Modern` and `Old`, so a Probhat,
Jatiya, Avro Easy, Munir Optima or Bornona session never offers ASCII and its
candidates are unaffected. `include_english` keeps its name and its place in the
`avro-ffi` C ABI. Two consequences worth naming: a prefix whose only alternative
to the preedit is the raw keys now shows a two-row card where it used to show
none, because `refresh_candidates` requires more than one candidate to open it;
and the autocorrect row moved from index 1 to index 2, which is why the shell
tests for it take two `Down`s.

**Reaching the row.** `2` on the number row, one `Down`, a page dot, the wheel
or a click all select index 1 and commit it through the same whole-word
replacement a Bengali candidate uses (`CompositionAction::Commit`), so the
English text replaces the preedit with nothing left behind.

**Evidence.** `crates/avro-core/src/suggestion.rs` (`pin`, the
`the_raw_keys_are_the_second_row_after_one_bengali_candidate`,
`the_raw_keys_keep_their_exact_case_and_punctuation`,
`the_raw_keys_are_never_offered_twice` and
`the_raw_keys_are_not_repeated_when_the_first_row_already_spells_them` tests),
`crates/avro-core/src/session.rs` (`a_fixed_layout_offers_no_candidate_list_at_all`,
`a_phonetic_session_offers_the_raw_keys_as_the_second_candidate`),
`crates/avro-ui/src/renderer.rs`
(`a_mixed_bengali_and_english_list_draws_both_rows`), and
`crates/avro-tsf/src/windows/tests.rs`
(`the_second_candidate_is_the_raw_keys_and_commits_them`,
`a_single_letter_prefix_puts_the_raw_key_second`).

---

## R-D41: The card has no shadow, and its theme follows Windows

**Decision.** The candidate card is drawn with no outer drop shadow, no shadow
padding and no shadow under the active pill. The bitmap the shell blits is
exactly the card: `RenderedPopup::card_inset_px` is `(0, 0)`, `width_px` is
`(card_width × scale).round()` and the corner outside the 12 px radius is the
only transparent pixel. The card's edge comes from its translucent surface over
the desktop and the 1 px hairline just inside it, which the reference card
defines as `border: 1px solid rgba(0, 0, 0, 0.08)` in light mode and
`rgba(255, 255, 255, 0.09)` plus an `inset 0 1px 0 rgba(255, 255, 255, 0.05)`
top hairline in dark mode. Every other token is the reference card's own value,
pinned channel by channel in `every_palette_channel_matches_the_reference_card`.

The theme is chosen by `ThemePreference`: `Auto` follows Windows'
`AppsUseLightTheme` under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, and `Light`
or `Dark` pin the card regardless. `avro-tsf` reads the system value on **every
paint**, re-reads the user's preference on **every show**, and repaints on the
`WM_SETTINGCHANGE` broadcast whose area is `"ImmersiveColorSet"`. The
preference lives in `%APPDATA%\Avro\settings.json` as `{"theme": "auto"}` and is
parsed by `Store::theme_preference`; an unreadable file, an unknown key or an
unknown value all read as `Auto`.

**Why.** The reference card is an edge-defined design: a translucent surface and
a hairline over the desktop. The renderer had grown a `row_shadow` halo under
the active pill and `ceil`ed the bitmap while rounding the drawn card, which
left a one-pixel transparent strip along the bottom — a shadow margin the design
never had, and one a shell would position the window by. Removing both makes the
blitted pixels exactly the card. For the theme, Windows has no message a text
service can rely on for a settings change inside another process' window, and
reading the registry is one `RegGetValueW` — so the value is read where it is
used (paint) and the broadcast is only a reason to paint again.

**What it binds.** `avro-ui` names no platform API, so the preference enum and
the palette live there and each shell supplies the system answer.
`Row_shadow` is gone from `Palette`, which is a breaking change for any shell
that named it. `WM_SETTINGCHANGE` is claimed by the popup's own window
procedure, so it never reaches a host; the popup stays `WS_EX_NOACTIVATE`, so
this costs the document nothing. A preference of `Light` or `Dark` keeps the
card readable on a desktop whose system theme the user does not want to change.

**Measured.** `cargo run -p avro-ui --example preview` writes both themes at
1 px card sizes with `card_inset_px == (0, 0)`; the light card is `#EFF3F7` at
96% with a white pill, and the dark card is `#22262E` at 94% with a `#333A47`
pill and its top hairline.

**Evidence.** `crates/avro-ui/src/candidate_model.rs` (`Palette`,
`ThemePreference`, `every_palette_channel_matches_the_reference_card`,
`a_preference_answers_the_theme_it_names`), `crates/avro-ui/src/renderer.rs`
(`paint_top_highlight`, the card-fills-its-bitmap and hovered-dot tests),
`crates/avro-tsf/src/windows/candidates.rs` (`system_light_apps`,
`is_immersive_color_change`, the `WM_SETTINGCHANGE` arm),
`crates/avro-tsf/src/store.rs` (`read_theme`), and
`crates/avro-tsf/src/windows/tests.rs`
(`only_the_colour_set_broadcast_repaints_the_card`).

---

## R-D42: The card is as wide as its longest word, up to the screen

**Decision.** The candidate card has no design width cap. Its width is the
shaped width of the longest word on the visible page plus the row's chrome, and
a long Bengali compound expands the card until the whole word is drawn. The only
thing that may ever shorten a word is the monitor: the host passes its work area
through `RenderOptions::with_max_width`, and `avro-tsf` computes it from
`GetMonitorInfoW`'s `rcWork` less a 12 px margin. With no limit the renderer
falls back to `FALLBACK_MAX_LOGICAL_WIDTH` (900 logical px), which is a guard
against a word longer than any screen, not a layout preference.

Measurement and painting now share one unconstrained shape. Both `shape` calls
pass `Buffer::set_size(None, None)`, so `cosmic-text` never wraps or clips while
measuring; each word is measured at **both** row weights and the wider answer is
kept, `ceil`ed, and given `WIDTH_SLACK` (2 px) of breathing room. The ellipsis in
`fitted` is reached only when a word exceeds the room the monitor leaves, and
`RenderedPopup::truncated` reports whether that happened.

**Why.** `MAX_LOGICAL_WIDTH` was 420 px and `layout` clamped the word to
`MAX_LOGICAL_WIDTH - chrome`, so any word wider than that was handed to `fitted`
and drawn as `পনেরোশো…`. The cap had no relationship to the screen: a 1920 px
monitor cut a word that had 1300 px of room. Worse, the measurement buffer was
given a fixed `MAX × 8` width while the paint buffer was scaled differently, so
measuring and painting could disagree and clip the last vowel sign of a word
that did fit.

**What it binds.** `MAX_LOGICAL_WIDTH` is gone; `RenderOptions` gained
`max_width_px` and `with_max_width`, and `measure` now takes `RenderOptions`
instead of a bare policy so a shell cannot size a window from different options
than it paints with. `RenderedPopup` gained `truncated`. A word that only just
fits is never flagged, so a shell can trust the flag. The card's right edge,
`place()` and `UpdateLayeredWindow` are unchanged in shape: a wider card is
simply a wider bitmap, and the existing `place` clamp already slides it left
when it would leave the work area.

**What would change it.** A host that cannot reallocate its surface per paint
would need a maximum width chosen up front; it would pass that through
`with_max_width` rather than reintroducing a constant inside `avro-ui`.

**Evidence.** `crates/avro-ui/src/renderer.rs` (`FALLBACK_MAX_LOGICAL_WIDTH`,
`WIDTH_SLACK`, `RenderOptions::max_logical_width`, both `shape` functions,
`fitted`, and the `a_long_bengali_word_expands_the_card_instead_of_truncating`,
`only_the_monitor_limit_ever_shortens_a_word`,
`the_monitor_limit_is_converted_from_physical_pixels`,
`measuring_and_painting_agree_on_a_long_word` and
`the_truncation_flag_says_which_words_the_screen_could_not_hold` tests),
`crates/avro-tsf/src/windows/candidates.rs` (`WORK_AREA_MARGIN_PX`,
`max_card_width`, and the `paint` call site), and
`crates/avro-tsf/src/windows/tests.rs`
(`a_wide_card_is_limited_by_the_monitor_and_slides_inside_it`).

---

## R-D43: The key sink claims a key only when it owns text

**Decision.** `avro_tsf::key::claims_key(vk, keyboard, composing, list_shown)` is
the single answer both `ITfKeyEventSink` callbacks use. While a word is in
progress or the candidate list is on screen it is the permissive answer —
`wants_key` plus the composition boundary, plus the list's own navigation keys.
With **neither**, the sink owns no text, so only a key that can start a word
(`starts_word`: letters, digits, numpad, OEM punctuation) is claimed; `Enter`,
`Space`, `Backspace` and `Tab` are returned to the host as `pfEaten = FALSE`,
untouched. `avro_core::Session::is_composing` answers whether the engine still
holds a word, and every commit — `Space`, `Enter`, `Tab`, `Escape`, punctuation —
leaves it `false` because `finish_word` clears both buffers.

**Why.** `wants_key` answers "could this key ever produce text", and it includes
`0x0D` and `0x20`. The sink asked that question, so `OnTestKeyDown(Enter)`
answered "mine" with no composition open. In Telegram Desktop (Qt) that was
enough to lose the key: the message was never sent, and the space committed a
moment earlier came back as `আমার|`. Worse, `OnKeyDown` then ran `Enter` and
`Space` through the range planner against a document it did not own — `Space`
with no composition took the `plan.insert.push(' ')` branch and *typed the space
through an edit session*, resetting the selection on text that was already
committed. Two questions had one answer; they now have two.

**What it binds.** The two callbacks must ask `claims_key` and nothing else, so
they cannot disagree about a key. `wants_key` stays the coarse "could produce
text" predicate and its doc says so. A candidate list is only ever shown while a
composition is open (`refresh_candidates` clears it when `composition_units` is
zero), so `list_shown` is a belt-and-braces term, not a second state.

**What would change it.** A shell that wants `Enter` to commit a word even with
no composition open would have to make that word exist first; there is nothing
for the sink to finish otherwise.

**Evidence.** `crates/avro-tsf/src/key.rs` (`starts_word`, `claims_key`,
`is_list_key`, and the `enter_and_space_belong_to_the_host_when_nothing_is_being_composed`,
`an_open_word_claims_the_keys_that_finish_it`,
`the_two_sink_callbacks_ask_the_same_question` tests),
`crates/avro-tsf/src/windows/service.rs` (`OnTestKeyDown` and `OnKeyDown` both
start with the filter), `crates/avro-core/src/session.rs`
(`is_composing`, and the `space_ends_the_word_and_leaves_the_session_with_nothing_in_progress`,
`every_commit_leaves_the_session_with_nothing_in_progress` tests), and the
`Sink` sequences in `crates/avro-tsf/src/windows/tests.rs`
(`amar_then_space_then_enter_sends_the_message`,
`multi_word_typing_keeps_enter_for_the_host`).

---

## R-D44: A committed candidate is learned, and the core owns the store but no file

**Decision.** `avro_core::learned::LearnedWords` is an OS-agnostic, I/O-free
store: a map from the typed prefix (`amar`) to the words committed for it
(`হামার`) and how often. It serializes to and from JSON (`to_json`/`from_json`,
the shape `{"amar": {"হামার": 2}}`) and to and from tab-separated text
(`to_text`/`from_text`). It is bounded by `LEARNED_CAPACITY` (4096 pairs,
least-used evicted first, deterministic tie-break) and `LEARNED_MAX_COUNT`.

`Session` owns one. `Session::suggestion` fills it into `SuggestionOptions`, and
`suggest` ranks a candidate by `Candidate::learned` **before** the dictionary
distance, adding a learned word no other source offers. The two pinned rows are
decided afterwards and never read the count: row one is the word the composition
shows, row two the raw keys in phonetic mode. `Session::learn(word)`,
`learn_for(keys, word)`, `learned_words`, `set_learned_words`, `learned_json` and
`load_learned_json` are the whole hook surface.

`avro-ffi` exposes `avro_engine_learn`, `avro_engine_learn_for`,
`avro_engine_learned_json` and `avro_engine_load_learned_json`; `c/avro.h`
documents them under the same "the library does no I/O" rule as the ANSI
mapping. `avro-tsf` persists the JSON to
`%LOCALAPPDATA%\AvroRust\learned.json` through `save_learned_async`, which writes
a uniquely-named temporary file on a detached thread and renames it over the
target.

**Why.** The Pascal engine learned every pick, so the word a user chose came
back at the top of the list. Leaving it out made the candidate list forget a
choice the moment the word was committed. The store cannot live in
`avro-core`'s own file handling - the crate may not do I/O - so the split is
data here, bytes there. `serde_json` was added to the crate for the codec only:
it is a data-format crate with no I/O and no OS surface, and `avro-dict`
already carries it for `suffix.json`.

**What it binds.** Ranking is a function of state the session owns, so a shell
must seed a new context's session (`set_learned_words`) or the first list of a
document ranks the plain way. Only an explicit choice is learned: `Space` on the
pinned row commits the composition's word and teaches nothing, which keeps the
learned store a record of decisions rather than of typing. The file is local, not
roaming: it is a cache of what this machine's user typed. A missing, unreadable
or malformed file reads as an empty store, so a corrupt cache costs one session
of learning and never the IME.

**What would change it.** A settings surface that turns learning off would gate
`Session::learn`; a shared profile across machines would move the file back to
`%APPDATA%`.

**Evidence.** `crates/avro-core/src/learned.rs` (the store, both codecs, the
capacity and eviction tests), `crates/avro-core/src/suggestion.rs`
(`Candidate::learned`, `a_learned_word_outranks_one_nobody_chose`,
`learning_never_moves_the_two_pinned_rows`), `crates/avro-core/src/session.rs`
(`a_committed_choice_is_learned_and_ranks_next_time`,
`a_learned_store_round_trips_through_the_session`),
`crates/avro-ffi/src/abi.rs`, `crates/avro-ffi/c/avro.h`, and
`crates/avro-tsf/src/store.rs` (`learned_path`, `save_learned_async`,
`a_learned_word_is_remembered_and_written_atomically`).

---

## R-D45: Every "the user moved on" signal finishes the word and takes the card away

**Decision.** `avro_tsf::windows::service::commit_and_dismiss` is the **one**
answer to every signal that the user has left the word they were composing:
an outside mouse click, a focus change, a popped context, or a host that ended
the composition itself. It forgets the engine's word, requests an `End` plan for
each context that still owns a composition (synchronous first, queued only if
the host refuses, which is what Word answers to a session begun from a window
procedure), and hides the candidate card. It is **idempotent**: the work is the
contexts that still own a composition, and the first call clears them, so a host
that also runs `TerminateComposition` or `OnEndEdit` a moment later finds
nothing left to do.

Four signals feed it:

* **Outside clicks** — the thread-local `WH_GETMESSAGE` hook that already owns
  the wheel now also watches `WM_LBUTTONDOWN`, `WM_RBUTTONDOWN`,
  `WM_MBUTTONDOWN`, `WM_NCLBUTTONDOWN` and `WM_NCRBUTTONDOWN` on the `PM_REMOVE`
  pass. A click whose cursor is outside the popup's rectangle finishes the word
  *before* the host processes the click, and the click itself is **not**
  swallowed: the caret still moves, the menu still opens, the chat still
  switches.
* **Focus** — `ITfThreadMgrEventSink::OnSetFocus` abandons when the focused
  document manager becomes `NULL` or a different one. `NULL` is the case a
  single-HWND host uses when the user clicks a widget that owns no input, and
  ignoring it is what left a card over the next widget.
* **Popped contexts** — `OnPopContext` finishes that context's word before its
  state is dropped.
* **The host's own edits** — `ITfTextEditSink::OnEndEdit` on a context compares
  the host's selection with the composition's range. A caret before the
  composition's start or after its end means the user moved away, so the word is
  finished. The sink never waits for the state lock (`try_lock`): a contended
  lock means the notification is about our own edit, and there is nothing to do.

`ITfCompositionSink::OnCompositionTerminated` keeps clearing the same state for
a composition the host ends itself, which is the fifth path.

**Why.** Word commits on its own when the user clicks away, so the service never
had to. A single-HWND framework — Qt (Telegram Desktop), Chromium/Electron —
reports neither a Win32 focus change nor a composition termination: the window
stays the same, the text store changes, and the shell was left with an open
composition and a card floating over the next widget. The click hook is the only
warning that arrives before the host has already moved the caret. The order
matters: finish the word first, then let the click through.

**What it binds.** The hook exists only while the card is visible, which is
coincident with a composition in practice (a list needs two rows). A click inside
the popup's rectangle is left alone, so selecting a candidate or a page dot still
works. `commit_and_dismiss` must never be called while holding the state lock:
the edit session it requests takes that lock to apply the plan.
`selection_outside_composition` treats a refused `GetSelection` or `Compare*` as
"keep the word", because a host that will not answer has told us nothing.

**What would change it.** A host that reports composition termination reliably
would not need the click hook; the other three signals would still be wanted for
the states it does not report.

**Evidence.** `crates/avro-tsf/src/windows/candidates.rs` (`message_hook`,
`outside_click`, `is_click`, `click_is_screen_coords`, `click_point`,
`point_outside`), `crates/avro-tsf/src/windows/service.rs`
(`commit_and_dismiss`, `selection_outside_composition`, `caret_outside`,
`advise_edit_sink`, `EditSink`, and the `OnSetFocus`/`OnPopContext` arms), and
the `a_click_is_classified_by_where_its_coordinates_live`,
`a_click_coordinate_is_two_signed_words`,
`a_point_inside_the_card_is_the_cards_own_click`,
`only_a_caret_that_left_the_word_ends_it` and
`finishing_with_nothing_open_is_harmless_and_repeatable` tests in
`crates/avro-tsf/src/windows/tests.rs`.

---

## R-D46: The Top Bar is an optional Slint target, and its state needs no display

**Decision.** The floating Avro Top Bar lives in `crates/avro-ui/ui/` as
`topbar.slint` — the window, the bar and its five popup menus — together with
the modern vector artwork in `ui/images/Default/`, with `src/topbar.rs` as the
Slint controller and `src/main.rs` as the `avro-topbar` demo binary. The whole of it is behind the **`topbar` feature**, which is off by
default, and the binary carries `required-features = ["topbar"]`.

What the bar *shows* is not behind that feature. `src/topbar_state.rs` is plain
Rust — `TopBarState`, `LAYOUTS`, `TopBarState::from_session` and
the `apply_*` hooks that write a mode, a layout, an output encoding and the Caps
Lock setting into an `avro_core::Session` — so every decision the bar makes is
covered by the ordinary `cargo test --workspace`, on a machine with no display.

The bar is drawn with the running Avro Keyboard's own geometry, in **SVG** so
the artwork stays sharp at any size or display scale. `ui/images/` holds
`background.svg` (285x30), `avro-logo.svg`, `arrow-down.svg`, the six icon
SVGs, and the over/down plates `btn-over|down.svg`, `exit-over|down.svg`,
`mode-over|down.svg` and `chevron-over|down.svg`. The sizes and positions are
the original's numbers (`TopBarWidth` 285, `TopBarHeight` 30, the emblem at
x=3, the 55x22 mode label at x=35, the 55x8 chevron at y=22 and the six 30x30
icons from x=92 in steps of 32). A button is its icon with a plate behind it
while the pointer is over it or it is pressed; the mode button shows the word
`English` or `বাংলা`. The window keeps that one size, so it cannot be resized
and leaves no grab border on the desktop.

Behaviour follows `uTopBar.pas`: **only the emblem drags the window** and opens
the main menu when clicked without moving; the empty part of the bar is not a
drag handle and shows no move cursor. The emblem carries the original's
`crMultiDrag` cursor (the arrow with the stacked pages, its 32x32 bitmap kept
in `ui/cursors/multi-drag.cursor` and installed by `src/topbar_cursor.rs` on the
bar window's `WM_SETCURSOR`), while every other control keeps the desktop's
default arrow. The mode label toggles English/বাংলা (and reads `ANSI` in
Bangla+ANSI); the chevron opens the layout menu; the keyboard opens the Layout
Viewer on a left click and the layout menu on a right click; the mouse opens
Avro Mouse; the gear opens the tools menu; the globe and the question mark call
the web and help actions; the last icon opens the exit menu. Hover and press
swap the button's artwork for its over or down SVG, so the button lights up blue
(or red, for Exit) while it is used.

The hover hint is a popup window of its own, like Delphi's `THintWindow`, not a
panel inside the bar: `src/topbar_hint.rs` paints a white panel with a 1 px 3D
border and the system drop shadow, sized `text + 6` px each way with the status
font, placed at the pointer's X and `CursorHeightMargin` below it (19 px for the
arrow, 29 px for the emblem's drag cursor). Entering a control arms it for 500 ms
(`Application.HintPause`, the two-line emblem and mode captions included);
leaving or pressing cancels it, and it hides itself after 2,500 ms
(`Application.HintHidePause`). While a popup menu is open no hint is armed or
shown, and opening a menu cancels a visible hint: hint and menu never appear
together, as in the original. The captions are `uTopBar.InitHints`'
own strings, with the mode hint naming the configured `ModeSwitchKey`.

The bar remembers where it was. A finished drag writes the window's position
into the shell's `settings.json` (`%APPDATA%\Avro\settings.json`) under
`topbar`, as `{"x": 1180, "y": 0}`, and the next run opens there. Only that key
is touched: the file's other keys, such as the card's `theme` (R-D41), are read
back and kept, and the write goes through a temporary file and a rename.
`src/topbar_position.rs` owns that file (and needs `serde_json`, hence the
feature); a missing, broken or read-only settings file only costs the
remembered position, never the bar.

The six menus are `uForm1.dfm`'s `Popup_Main`, `Popup_LayoutList`,
`Popup_Tools`, `Popup_Web`, `Popup_Help` and `Popup_Exit`, with their captions
in the original's order and spelling: main is *Toggle keyboard mode / Jump to
top / Jump to system tray*; layout is the six layouts, a rule, *Locate keyboard
layout...* and *About current keyboard layout...*; tools carries its
twenty-four entries; web, help and exit carry theirs. A row is 22 px high with
a 16 px check column, which is what the original's own menus measure.

They are drawn **inside the bar window**, below the bar, and the window grows to
`open-menu`'s height (and width, for the 350 px tools menu) while one is open.
`PopupWindow` was the first choice, but this backend draws a popup inside its
parent window, so every menu was clipped to the bar's 30 px. A menu row is
`min-height`/`max-height` 22 px so the row layout cannot stretch it; clicking a
row acts and closes the menu, and a click on the bar or in the space around the
panel closes it too. Entries whose engine does not exist yet answer the
`menu-command` callback with their label rather than pretending.

**Why a feature and not a dependency.** `avro-tsf` links `avro-ui` into the text
service DLL. A text service is loaded into every host that focuses a document;
giving it a windowing toolkit, a GL renderer and a winit backend would bloat that
DLL, pull a graphics stack into processes that never draw a bar, and slow every
build. The feature boundary keeps the candidate-card path exactly as it was.

**Why Slint 1.17 and not 1.19.** `slint` 1.18 and later depend on `read-fonts`,
which wants `once_cell ^1.21`; `upodesh 0.4` — the shipped Bangla dictionary and
the data the 1713-case corpus is built on — pins `once_cell ~1.20`. Neither side
can move: bumping `upodesh` would change the word list, and downgrading
`read-fonts` would break the toolkit. 1.17 is the newest release whose graph
resolves, so it is what the workspace takes.

**Licensing.** Slint is `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR
LicenseRef-Slint-Software-3.0`. `deny.toml` allows the royalty-free identifier
and still refuses GPL-3.0, which is the whole point of the allow-list; the
royalty-free arm asks for a visible attribution widget, and the About popup in
`topbar.slint` carries Slint's own `AboutSlint`.

**What it binds.** `avro-ui` now depends on `avro-core`, so the bar can write
into a `Session` directly; the two crates do not cycle. The build script is
always compiled but compiles the `.slint` files only when
`CARGO_FEATURE_TOPBAR` is set, and a build dependency never reaches the
artefact. The build script watches `topbar.slint` and every file in
`ui/images/`, because the compiler embeds the SVG artwork and does not track
the files it reads.

**What would change it.** A shell that wants the bar in its own process would
depend on `avro-ui` with `features = ["topbar"]`; a move to a different
`once_cell` resolution would let Slint 1.19 back in.

**Evidence.** `crates/avro-ui/ui/topbar.slint`, `ui/images/`, `build.rs`,
`Cargo.toml` (the feature and the binary), `src/topbar.rs`, `src/main.rs`, and
the `src/topbar_state.rs` tests
(`the_bar_opens_on_the_originals_defaults`,
`the_layout_menu_offers_the_six_layouts_and_refuses_anything_else`,
`the_bar_drives_a_session_and_reads_it_back`,
`the_caps_setting_keeps_the_other_typing_settings`).


## R-D48: The Settings dialog is an optional Slint target that draws the original's own controls

**Decision.** The "Customize Avro Keyboard" dialog is
`crates/avro-ui/ui/settings.slint` — one window and its seven pages — behind the
**`settings` feature**, the same optional-target rule as the bar (R-D46): a text
service links this crate and must not carry a windowing toolkit. `src/settings.rs`
is the window's Rust face and `examples/settings_shot.rs` renders it, because a
dialog this size can only be judged by eye.

Nothing in the file comes from `std-widgets`. The original is a Win32 dialog: an
accent-filled 14px check box, a 14px radio whose rim and 6px dot are `#0067c0`
when picked, an etched group box whose caption sits *on* the top edge over a
patch of window background, a 137x31 selected row with a 3x18 accent bar, and a
footer of measured button widths. No toolkit draws that, so the file draws it:
`Cb`, `Rb`, `Fieldset`, `Btn`, `Select`, `Slider`, `SideItem`, `Tick`, `Gear`,
`BarPreview` and the `TitleBar` with its caption glyphs are its own components,
and they *are* the design.

The geometry is measured, never composed. Every number came from a screenshot of
the original at 1x (`target/settings-ref/` is the scratch copy, not committed):
the window is 604x438 in `#f3f3f3` inside a 1px `#dcdcdc` frame; the title bar is
30px with a 16px accent disc at x12 and caption glyphs centred on x503, x541 and
x577; the heading row is a 28px disc at (17, 42), a 15px bold caption at x57 and
a 78x25 Help button at x509; the page list is 152x312 at (15, 79) with 34px rows
and the current row's label 7px further in than the others, exactly as the
screenshot shows; the content column hangs at (178, 87) as a 403-wide board; a
check box's label is 21px in from the box, rows are 16px apart for check boxes
and 21px for radios; the footer's buttons are 74/76/76px, 24px tall, ending at
x587. The controls are absolutely positioned for the same reason the bar's nine
controls are (`topbar.slint`): a fixed-size board keeps the original's own gaps.

Two numbers are the state's, not the design's. The whole dialog is one
`export global Settings` — one property per option, plus the two string arrays
the page list and the heading are made of — so any component can read and write
it without threading a property through seven pages. The component itself
exposes only `active-tab` (two-way bound to the global) and the three callbacks
`apply-settings`, `cancel-dialog` and `open-help`. The six pages the reference
does not show (Interface, Global Hotkeys, Locale/Language, Avro Phonetic, Fixed
Layouts, Global output) are laid out on the same rhythm and carry the controls
the original's seven panes carry.

The build script compiles the file with `compile_with_output_path`, not
`compile_with_config`. The latter names its output through
`SLINT_INCLUDE_GENERATED`, and a build script can only point that variable at one
file — so the second window would silently take the first one's module.
`src/settings.rs` includes `$OUT_DIR/settings.rs` by path instead, which keeps
`topbar` and `settings` independent: either can be built alone, and building both
still gives each window its own generated module.

Four deviations, each deliberate:

1. **The frame is the platform's in a real window.** The reference's title bar —
   the icon, the caption and the Windows 11 minimize/maximize/close glyphs — is
   the operating system's frame around the dialog, not the dialog, and the
   rounded corners are that frame too. A real window therefore sets
   `native-chrome` and shows only the body, 604x407; drawing the bar as well
   would show two title bars, which is exactly what the first live run did. The
   drawn bar stays for the renderer with no display, which has no frame to
   borrow and has to draw the whole window to be compared with a screenshot.
2. **The text is rasterised by the machine, not by ClearType.** 98.9% of the
   pixels that differ from the screenshot are within 2px of an ink pixel; every
   box, rule, accent region and text position matches within a pixel.
3. **`design-width` / `design-height` are exported.** Slint reports a window's
   size only once a platform has given it one, and `examples/settings_shot.rs`
   has to size its buffer before the first frame; exporting the two numbers keeps
   one source of truth instead of a second copy in the harness.

**What it binds.** `avro-ui` gains the `settings` feature (`dep:slint` only — the
dialog needs no window of its own) and the `settings-shot` feature, which adds
`slint/renderer-software` for the example. The gates job compiles and renders it
on all three platforms: a feature-gated target is invisible to
`cargo test --workspace`, which is how the Top Bar's own `.slint` file rots.

**What would change it.** A page that needs a control the file does not have — a
tree, a list with columns — would add one component, not pull in `std-widgets`.
Where the options are remembered is R-D49.

**Evidence.** `cargo run -p avro-ui --features settings-shot --example
settings_shot -- --out target/settings-shot/all.png --tab all` writes seven
604x438 PNGs plus a 4306x456 montage (471 to 1560 distinct colours per page, and
a warning on stderr if a page comes out uniform). `cargo run -p avro-ui --features settings --example settings_live -- --settings scratch.json` opens the same file in a real window: measured client area 604x407, one title bar, every control where the screenshot puts it. Against the reference
screenshot the render agrees on every blue anchor to the pixel — title icon
x12..27 y7..22, heading disc x17..44 y42..69, check box x195..208 y108..121, radio
dot x217..230 y209..222, Ok button x347..420 y402..425, page-list accent bar
x27..29 y93..110 — with 5.93% of pixels differing by more than 16, 98.9% of them

> **Updated by R-D52.** That agreement holds for the five-group General page of
> the reference. R-D52 grew the page to nine groups (the original's full
> registry schema), so it is now two columns and tab 0 differs from the
> screenshot by 8.77 % instead of 5.93 %. The other six pages and every measured
> control anchor are unchanged.
within 2px of an ink pixel, and a mean absolute error of 5.46. The render is what
found the two bugs worth recording: a `Path` with a `width` but no `viewbox`
scales its bounding box to fit (the tick was drawn across the whole check box),
and `MinimalSoftwareWindow` never sizes itself (the first harness run wrote a 1x1
PNG).

## R-D49: The dialog's options are one key of the shell's settings file, and only Apply writes it

**Decision.** Every option the dialog edits is stored in
`%APPDATA%\Avro\settings.json` under the **`dialog`** key, beside the Top Bar's
`topbar` (R-D46) and the card's `theme` (R-D41):

```json
{"theme": "dark",
 "topbar": {"x": 1180, "y": 0},
 "dialog": {"start_with_windows": true, "startup_run_mode": "last-used",
            "transparency_level": 114, "bangla_locale": "bangladesh"}}
```

`src/settings_file.rs` owns that key and holds **no Slint type**, so a headless
tool can read the options the dialog saved without linking a windowing toolkit;
that is why it is the `settings-file` feature and `settings` is
`settings-file` plus Slint. `src/settings.rs` is the bridge: `apply` copies a
`DialogSettings` into the window, `collect` copies the window back out.

The merge rules are `topbar_position.rs`'s, for the same reasons: a save reads
the file, edits the `dialog` object **in place**, and renames a temporary file
over the target. Saving the dialog cannot delete the bar's position or the
card's theme, a key inside `dialog` that this version does not know survives, and
a crash cannot leave half a settings file behind. A missing file, a file that is
not JSON, a `dialog` that is not an object and a field of the wrong shape each
cost only that field.

**Apply is the only button that writes.** Cancel and the close button put the
last saved options back (`bind_settings_file`), and `Ok` applies and then closes.
Until Apply is pressed the changes are the dialog's alone, which is what three
buttons labelled Ok / Cancel / Apply have to mean; saving on every click would
make Cancel a lie.

Options are **ids, not display names or control labels**: `"last-used"`, not
the combo's index; `"tray"`, not the radio's index. An
id this build does not know reads as the documented default, never as an error:
the file is edited by hand as often as by the program, and `"startup_run_mode":
"from-the-future"` must not stop the dialog from opening. A transparency level
outside `0..=255` is clamped, because `900` is a typo, not a request.

One list is the `.slint` file's, and the bridge reads it out of the window rather
than carrying a copy: `hotkey-choices` (one list for all five hotkey combos, so a
key is stored by name — `"F9"` — and a reordering of the combo cannot change what
a saved key means). The radio buttons and the two
remaining combos stay indexed, because their choices *are* their order; that
order is the order of the `…::ALL` constants in `src/settings_file.rs`, and the
`.slint` file says so where the properties are declared.

`DialogSettings::default()` is what a fresh profile means — start with Windows,
show the splash, run as the UI mode used last time, transparency 114, Bangladesh.
It is the value `load` falls back to field by field, and a test pins it, because
a change there changes what every user without a settings file reads.

**What it binds.** `cargo test -p avro-ui --features topbar,settings,settings-shot
--lib` covers the file's rules and the bridge. The bridge's one possible defect
is a field copied into the window and not out of it (or the reverse), which no
amount of reading the two functions finds reliably, so a test passes a
`DialogSettings` where no field holds its default through a window and asserts
it comes back equal — the same technique the JSON round-trip test uses. That
test found a real bug before it shipped: the shared `hotkey-choices` list did
not contain `F12`, so five saved hotkeys all loaded as `F9`.

**What would change it.** A shell that wants the options without a roaming
folder would read them from somewhere else and pass the path in; `settings_path`
is the only place the location is decided. A dialog that gained more than one
"restore" level (a per-user and a per-machine profile) would need the merge to
understand layers, not another key.

**Evidence.** `crates/avro-ui/src/settings_file.rs` and its nine tests —
`every_option_survives_a_save_and_a_load`, `every_choice_round_trips_its_id_and_its_index`,
`the_defaults_are_the_documented_ones`,
`saving_the_dialog_does_not_delete_the_bar_or_the_theme`,
`a_partial_file_keeps_the_defaults_for_what_it_does_not_name`,
`a_broken_settings_file_reads_as_defaults_and_is_repaired`,
`an_unknown_option_reads_as_the_default_rather_than_failing`,
`a_transparency_level_outside_the_range_is_clamped`,
`a_missing_folder_is_created`; `crates/avro-ui/src/settings.rs` and its test
`every_option_survives_a_trip_through_the_window`; `ui/settings.slint`'s exported
`Settings` global, which carries the options, the shared lists and the
page index. Measured: `cargo test -p avro-ui --features topbar,settings,settings-shot
--lib` — 189 passed, 0 failed; tab 0 of the render is unchanged by the new
plumbing (15691 pixels differ from the reference screenshot by more than 16,
98.9% of them within 2px of a text glyph, mean absolute error 5.46).

## R-D50: The Top Bar's menus and the Settings dialog change one record, and the bar is a view of it

**Decision.** The original Avro Keyboard offers the same dozen options twice: as
check boxes and radio buttons in the Settings dialog, and as Tools-menu entries.
Both are kept, and they are wired to **one record**, not to each other:

```
  Tools menu ─┐
              ├─▶ DialogSettings ──▶ Top Bar window ─▶ what the user sees
  Dialog ─────┘         │
                        └──▶ settings.json (`dialog` key, R-D49)
```

So `src/shell_options.rs` is the only table that turns a menu label into a change
of `DialogSettings` (`menu_command`), and `src/shell.rs` is the only thing that
applies the record to a running bar (`apply_to_bar`). Neither reads the bar to
decide what to do, which is what makes a check mark and a check box incapable of
disagreeing. `Settings` (the `.slint` global) holds no state of its own: it is
where the dialog renders the record.

The three "… Options" entries are ways *into* the dialog rather than switches:
*Options…* opens it at General, *Avro Phonetic Options* at Avro Phonetic and
*Fixed Keyboard Layout Options* at Fixed Layouts. The
other entries flip the option of the same name, and the bar's menu rows now carry
`has-check`/`checked` bound to the record, so the menu shows the dialog's state.

Three behaviours are inherited rather than reinvented:

1. **A value the build does not know reads as its default.** The file is edited
   by hand as often as by the program, so a typo changes nothing and is never
   written back as a failure.
2. **Only Apply writes the dialog's key.** A menu switch writes too, because a
   menu is not a dialog with a Cancel button — there is nothing to cancel.
3. **Output mode and Caps Lock write back.** The bar switches those two on its
   own (its Tools-menu rows), so their callbacks write the record; otherwise the
   next Apply would quietly undo a click the user just made.

One thing is deliberately **not** wired, and a shell that needs it knows why:

* **Hotkeys, locale, phonetic and fixed-layout behaviour** are stored and are
  *not* engine rules this crate owns: `avro-core` decides what a keystroke means,
  and a shell reads `DialogSettings` from the file to configure its session.
  The dialog is where they are edited, not where they are enforced.

(Transparency was in this list when R-D50 was written. R-D53 wired it: the bar is
made a layered window and given the stored alpha.)

**What it binds.** `topbar` now implies `settings-file` (the bar needs the option
record's types), and `src/shell.rs` exists only when both `topbar` and `settings`
are on. The `avro-topbar` demo calls `shell::attach` and `shell::bind_session`;
run it with `cargo run -p avro-ui --features topbar,settings --bin avro-topbar`.

One defect was fixed beside this work: the bar's `PositionStore` read
`AVRO_SETTINGS` and then wrote the real profile anyway. It now reads and writes
`settings_file()`, so a harness — or a run with a scratch profile — cannot touch
the user's file.

**What would change it.** A shell that stores options per user rather than per
file would pass a different path to `shell::attach`; a menu that needs an option
the table does not know is a row in `menu_command` and a property on the bar,
never a second source of truth.

**Evidence.** `cargo test -p avro-ui --features topbar,settings,settings-shot
--lib` — 222 passed. The wiring test
`shell::tests::the_menu_and_the_dialog_change_one_record_and_the_bar_follows`
drives the real Slint callback (`invoke_menu_command`) with no display and
asserts, in one run: a Tools switch ("Character mode")
moves the bar's property, the dialog's record **and** the JSON file together; an
"… Options" entry opens the dialog on the page it names; pushing the record
reaches the bar; Measured end to end on
this machine, with a scratch `AVRO_SETTINGS`: the dialog and the bar agreed on one record while
`%APPDATA%\Avro\settings.json` was left exactly as it was. The dialog's render is unchanged by all of this — tab 0
still matches the reference screenshot to the pixel measurements R-D48 records.
## R-D51: The bar's edge is a magnet and a floor, and its hints and menus follow the original

**Decision.** Three behaviours the directive asked for are settled from what the
original actually does (`docs/REVERSE_ENGINEERING.md` §2–§3a) rather than from
the directive's own numbers.

**The top edge is a magnet and a floor.** `topbar_position::snap` docks the bar at
`y = 0` when a drag puts it at the edge or within **20 px** below it, and clamps
anything above the edge to 0 — the original has no vertical freedom at all (it
stores only `TopBarPosX` and its window measured `y = 0`), so a bar cannot be
above the screen. One predicate, `is_docking`, answers both questions, because the
hint the window draws while dragging and the position a release takes must not be
able to disagree. The magnet works *during* the move, not only on release, and a
release re-snaps the stored position so the file and the window hold the same
number. 20 px is this project's number; the doc says so.

**Hints are the original's sentences.** Delphi shows them in a `THintWindow`, a
21 px panel of its own; `ui/topbar.slint` draws the same 21 px strip under the
bar in the tooltip colours, and `topbar::hint_for` returns the strings extracted
from the binary (`Drag to move TopBar. Click for menu.`, `Click here to start
Bangla typing`, `View current keyboard layout with Layout Viewer.`, `Click and
type Bangla with Avro Mouse (onscreen Bangla keyboard).`, `Help menu`). The mode
button's hint follows the mode, because it describes what a click will do. A popup
menu takes precedence over a hint, which is why `extra-height` checks the menu
first. The hint appears on hover and goes on press, never on the bar's background.

**The layout list is the installed files, and a layout row has its own menu.** The
menu was a hard-coded six labels and was **wrong**: it listed `Avro Phonetic
(English to Bangla)`, which is not a file, and omitted `Bijoy Layout` and `Kyo
Arabic Easy (Arabic Phonetic)`, both of which ship — and `Bijoy Layout` is the
machine's `DefaultLayout`. `topbar::discover_layouts` now returns the six compiled-in labels, with the
built-in phonetic mode as the first row, and never returns an empty menu. The list is compiled in, so there is no directory seam to own.

Right-clicking a layout row opens the five actions the directive names — `Edit`,
`Export`, `Check For Update`, `Read Description`, `Delete` — as a second panel
beside the list (Windows opens a context menu where the pointer is, not as a
submenu). `MenuRow` gained a `right-clicked` callback for that, and
`bind_layout_commands` hands `(action, layout)` to the shell: the bar does not
edit or delete a file itself, because the files belong to a layout editor that
does not exist yet.

**What it binds.** `ui/topbar.slint`'s `extra-height` now derives the layout menu's
height from `layouts.length` instead of a constant, so a bar with seven layouts
does not clip the eighth row. The bar still reports **nine controls** (eight icons
plus the text mode button) and the dialog's render is unchanged.

**What would change it.** A per-monitor magnet needs the monitor under the pointer,
which Slint 1.17 does not expose; the snap is therefore against the top of the
virtual screen, which is the primary display's edge, and a second monitor above it
would need a platform query. A real layout editor would take over the five context
actions; the hook already carries which layout they were invoked on.

**Evidence.** `topbar_position::tests` (`a_drag_near_the_top_edge_docks_flush`,
`the_top_edge_is_a_floor_even_far_away`, `the_docking_hint_and_the_drop_agree`,
`a_snapped_position_is_already_snapped`) and `topbar::tests`
(`a_layout_file_stem_becomes_the_menu_label`,
`the_layout_menu_is_the_installed_files_after_the_built_in_mode`,
`a_missing_layout_directory_still_offers_the_built_in_mode`,
`every_control_has_a_hint_and_the_mode_hint_follows_the_mode`). Measured: 230
tests pass; `cargo fmt --all -- --check` clean; `cargo clippy --all-targets
--features topbar -- -D warnings` clean; `--report` still lists nine controls; the
dialog's tab 0 render is still 604x438 with the same 471 distinct colours and the
same 5.93 %/5.46 agreement with the reference screenshot.

## R-D52: The dialog's options are the original's registry schema, one field per key

**Decision.** The Settings dialog no longer carries the eleven options the
reference screenshot showed; it carries **55**, one for every key the original
engine actually stores (`docs/REVERSE_ENGINEERING.md` §2), plus two this project
needs and the original answers elsewhere. The model is the schema: adding an
option means adding a registry key's counterpart here, not inventing a widget.

`DialogSettings` went from 36 to 55 fields in this pass. What came in, with the
registry key it mirrors and its default:

| Field | Key | Default |
|---|---|---|
| `show_startup_wizard` | `DontShowStartupWizard` (`NO`) | `true` |
| `app_theme` (`windows`/`light`/`dark`) | `AppThemeMode` (`WINDOWS`) | `windows` |
| `show_layout_switch_notification` | `ShowLayoutSwitchNotification` | `true` |
| `show_ansi_switch_notification` | `ShowAnsiSwitchNotification` | `true` |
| `hotkey_ansi_version_switch` | `AnsiVersionSwitchKey` | `CTRL + SHIFT + F12` |
| `follow_caret` | `FollowCaretByDefault` | `true` |
| `save_candidate` | `SaveCandidate` | `true` |
| `add_to_phonetic_dict` | `AddToPhoneticDict` | `true` |
| `caret_sniffer` | `EnableCaretSniffer` | `true` |
| `ansi_version` | `AnsiVersion` (`V5 …`) | `v5` |
| `unicode_toggle_shortcut` | `UnicodeToggleShortcut` | `false` |
| `ansi_toggle_shortcut` | `ANSIToggleShortcut` | `false` |
| `default_layout` | `DefaultLayout` (`Bijoy Layout`) | the phonetic mode |
| `show_layout_on_top` | `ShowLayoutOnTop` | `true` |
| `layout_viewer_size` (25–200 %) | `LayoutViewerSize` (`80%`) | `80` |
| `tray_hint_show_times` (0–10) | `TrayHintShowTimes` | `2` |
| `top_hint_show_times` (0–10) | `TopHintShowTimes` | `2` |
| `snap_to_top` | *this project's* (R-D51) | `true` |
| `topbar_always_on_top` | *this project's* | `true` |

**Transparency is a percentage, because the original's is.** `transparency_level`
is now `u8` in **0..=100** with default **80**, not the 0..=255 the mock-up drew:
the engine stores `TopBarTransparencyLevel = 80` and means 80 %. A hand-edited
`900` clamps to 100 and `-3` reads as the default; the two project-only fields
above are documented as such in the model rather than mirroring a key.

**The ANSI encodings are files, not an enum.** `settings_file::ansi_dir` finds
`%PROGRAMDATA%\Avro Keyboard\AnsiMapping` (with `AVRO_ANSI_DIR` as the harness
seam), and `ansi_version_ids` lists the seven `.AvroEnco` files as `v1`…`v7` with
their full names as labels. The dialog's combo is filled from that list, so the
selector offers what is installed rather than a hard-coded five.

**The lists are filled before the file is read.** `ansi_version` is an id and
`default_layout` is a label, so `shell::attach_with_choices` sets `set_ansi_versions` and `set_layout_choices` **before**
`settings::load`. A setter given an empty list leaves the combo's documented
default rather than blanking it.

**The General page is now two columns, and that is a visible change.** Nine groups
(the reference's five plus app theme, Top Bar behaviour and the wizard) cannot fit
the page's 403x302 at the reference's spacing without shrinking controls, so the
page is two columns (240 + 9 + 154) with the original's five groups on the left
and the three new ones on the right. Controls keep the reference's 14 px boxes,
12/13 px Segoe UI and 22 px row pitch; only the boxes are narrower and some labels
are shorter ("Start with Windows"). Every other page kept its layout, with the
Global Hotkeys rows at a 45 px pitch and the two lower Avro Phonetic groups side
by side. Measured after the change: no page's content reaches below y=379 in a
content box that ends at y=389, and no page ink is right of x=580.

**What it binds.** The dialog's render no longer matches the reference screenshot
on tab 0 (8.77 % of pixels against 5.93 % before, and the R-D48 note says so). The
six other pages, the measured control anchors and the Top Bar are unchanged. The
JSON gained 19 keys; an old file loads with the new fields at their defaults and
saves back complete, because `settings_in` is field-by-field and `write_fields`
writes every field.

**What would change it.** `close_button_mode` still carries the mock-up's third
option (`ask`) beside the original's two (`MINIMIZE TO TRAY`, `EXIT`); dropping
`ask` would make the dialog match the engine exactly and lose a behaviour this
project already had. A layout editor would make `default_layout` a picker over
installed layouts rather than a label the shell fills.

**Evidence.** `crates/avro-ui/src/settings_file.rs` (55 fields; the round-trip
test pins every field non-default, so a field added to the struct but not to the
file fails), `crates/avro-ui/src/settings.rs` (`apply`/`collect`/`set_ansi_versions`
/`set_layout_choices`), `ui/settings.slint` (every field has a control; the
`.slint` defaults are asserted equal to `DialogSettings::default()`), and
`settings_file::tests::the_ansi_encodings_are_discovered_as_ids_and_labels`.
Measured: `cargo test -p avro-ui --features topbar,settings,settings-shot --lib` —
195 passed before integration, **231** with the TopBar work merged; `cargo fmt
--all -- --check` clean; `cargo clippy --all-targets --features
topbar,settings,settings-shot -- -D warnings` clean; seven 604x438 pages render,
each with 9,383–15,843 dark-ink pixels and 395–1,560 distinct colours; `--report`
still lists nine TopBar controls. A script cross-checks that every field is
declared, bound, applied, collected and persisted: "55 fields, every field is
declared, bound and persisted".

## R-D53: The bar fades by becoming a layered window, and only while it is idle

**Decision.** The transparency setting is applied for real. The original bar
measured `WS_EX_LAYERED` (`docs/REVERSE_ENGINEERING.md` §3) and stores
`TopBarTransparencyLevel = 80`; Slint 1.17 has no per-window opacity and does not
hand out the native handle, so `src/topbar_transparency.rs` does both missing
halves itself:

* **The alpha is arithmetic, not drawing.** `alpha_for` maps the stored
  percentage to the byte `LWA_ALPHA` takes (`80 % → 204`, `0 → 0`, `> 100 → 255`),
  and `alpha_for_state(active, fade, percent)` is the single rule for what the
  bar's opacity should be: an active bar, or a bar with the fade switched off, is
  always 255.
* **The window is found by title, and made layered before it is faded.** Slint's
  window is a plain topmost popup with no `WS_EX_LAYERED`, and
  `SetLayeredWindowAttributes` does nothing to a window without it, so `apply`
  first adds the bit with `SetWindowLongW(GWL_EXSTYLE, … | WS_EX_LAYERED)` and
  then sets the alpha. Nothing private is reached for: the handle comes from
  enumerating **this process's** windows for the title this crate itself sets
  ([`WINDOW_TITLE`]), through three `user32`/`kernel32` imports rather than a new
  `windows`-crate dependency. Off Windows `apply` answers `false` and the bar
  keeps full opacity, because compositing elsewhere is not this project's claim.

**"Idle" is two facts, not a guess.** The bar reports the pointer entering and
leaving its own row (`hover-changed`) and a menu opening and closing
(`menu-changed`); the controller keeps the pair in `Activity` and recomputes the
alpha from it. Either one makes the bar fully opaque, so moving the pointer onto
the bar, or opening any menu, restores it, and leaving both fades it again. The
alpha is applied once at startup and once again 400 ms later, because the native
window does not exist until the platform maps it — without that second call a bar
that is idle from the first frame would stay opaque until something happened to
it.

**The setting reaches it through the one path that already existed.** Nothing new
was added to the wiring: `shell_options::apply_to_bar` now also sets
`ui.semi-transparent` and `ui.transparency-percent` and then calls
`AvroTopBarController::refresh_transparency`, and the dialog's Apply already calls
`apply_to_bar` (R-D50). So changing the slider and pressing Apply fades the bar
immediately, with no restart.

The same repair makes the bar the *kind* of window the original's is. Slint opens
a plain topmost popup with `WS_EX_APPWINDOW`, which keeps a taskbar button for a
bar that is not an application; `apply` therefore sets `WS_EX_TOOLWINDOW` and
**clears** `WS_EX_APPWINDOW` in the same call. Measured afterwards:
`ex=0x00080198`, `layered=True`, `toolwindow=True`, `appwindow=False`,
`alpha=204` — the original's own set (`LAYERED | TOOLWINDOW | TOPMOST |
WINDOWEDGE`) minus `CONTROLPARENT`, which a borderless bar has no use for.

**What it binds.** `crates/avro-ui/src/topbar_transparency.rs` is behind `topbar`
(it is the window's own behaviour). The three new unit tests run on every platform
because the alpha maths is pure; the Win32 half is exercised at run time.

**What would change it.** A compositing toolkit on another platform would give
`apply` a second implementation; a bar that should also leave the taskbar needs the
`WS_EX_TOOLWINDOW` hide/show dance above; and a shell that keeps the bar always
opaque would simply pass `fade = false`.

**Evidence.** Measured on Windows against the running bar with
`GetLayeredWindowAttributes`, using profiles written to a scratch
`AVRO_SETTINGS`:

| `transparency_level` | `semi_transparent` | alpha read back | expected |
|---|---|---|---|
| 40 | true | **102** | 102 |
| 80 | true | **204** | 204 |
| 100 | true | **255** | 255 |
| 40 | false | **255** | 255 |

and the window reports `layered=True … flags=0x2` (`LWA_ALPHA`). Before the
`WS_EX_LAYERED` step was added the same probe returned `layered=False,
alphaRead=False`, which is how that step came to be there. Unit tests:
`a_percentage_becomes_the_alpha_lwa_alpha_takes`,
`an_active_or_unfaded_bar_is_fully_opaque`, `the_percentage_is_monotonic`. Gates:
`cargo test -p avro-ui --features topbar,settings,settings-shot --lib` — **234
passed**; `cargo fmt --all -- --check` clean; `cargo clippy --all-targets
--features topbar,settings,settings-shot -- -D warnings` clean; `--report` still
lists nine controls; the dialog's render is unchanged.

## R-D54: Nested submenus are a deliberate extension, used where the layout list outgrew its panel

**Decision.** The directive asks for multi-level menus; the original's are flat
(R-D51 and `docs/REVERSE_ENGINEERING.md` §3a give the arithmetic: the layout panel
is 183 px, exactly eight flat 22 px rows). Both facts are kept, in the only way
that is honest: the **capability** exists and is tested, and the one place it is
used says on its face that it is this project's addition.

The layout list is **six compiled-in labels** — the built-in phonetic mode plus
five fixed layouts — and six flat rows
plus a rule and two commands is a long menu on a 285 px bar. So the list now
carries:

```
Avro Phonetic (English to Bangla)     ← the built-in mode, its own row
Bangla Layouts ▸                      ← 5 fixed layouts
Other Layouts ▸                       ← empty unless a label names another script
────────────────────────────
Locate keyboard layout...
About current keyboard layout...
```

**How the nesting works.** `MenuRow` gained `has-submenu` (the arrow) and a
`hovered` callback; the parent starts a 200 ms `Timer` on hover and opens the
child panel from it, so moving down a menu does not flash panels, and a click
opens it at once. The child is a second `MenuPanel` anchored at
`23 + 262 = 285 px`, i.e. flush with the parent's right edge, which is where a
Windows submenu sits. Both panels belong to `open-menu == 3`: `submenu` (`0` none,
`1` Bangla, `2` other) decides which one, and `extra-height`/`extra-width` grow the
window by `max(parent, child)` and by the child's 200 px, so nothing is clipped.
Leaving the layout menu clears `submenu`; the existing click-outside strip closes
everything, because a click there sets `open-menu = 0`.

**The grouping is by name, because the format carries no language field.** The
layout labels are the only signal there is. `group_layouts`
therefore puts a label under "Other Layouts" when it mentions Arabic or English and
under "Bangla Layouts" otherwise — a rule that matches the shipped set exactly
(the shipped fixed layouts are all Bangla). A machine whose layouts are all
Bangla gets no second group rather than an empty submenu, and returning a single
group restores the flat list, so parity over usability is one function away.

**What it binds.** The right-click context menu (R-D51) now works from inside the
submenu too: `layout-context-requested` takes the layout's **label** instead of an
index into the flat list, because a label is what both the flat row and a submenu
row have. `--report-menus` prints the whole tree — rows, the two submenu sizes, the
anchor and the entries — so the nesting can be checked on a machine with no
display, and `AVRO_MENU=<menu>[:<submenu>]` opens a menu at startup for the same
reason `AVRO_MENU` exists.

**What would change it.** A real language field in the layout format would replace
the name test; more than two scripts would want a group per script instead of
"Other"; and a user preference for the original's flat list would be a switch that
returns one group.

**Evidence.**
`cargo run -p avro-ui --features topbar --bin avro-topbar -- --report-menus` on the
installed layouts prints `5 rows, height 117 px` with `Bangla Layouts ▸ (5
entries, submenu height 138 px)` and `Other Layouts ▸ (1 entries, submenu height
28 px)` over the real files (`Avro Easy`, `Bornona`, `Munir Optima`, `National (Jatiya)` and `Probhat`), with
one group and no "Other". Captured from the running bar with
`AVRO_MENU`: `3` → window **285×147** (bar 30 + menu 117), `3:1` → **485×168**
(bar 30 + `max(117, 138)`, width 285 + 200), and the child panel's ink is **1002
px in 6 text bands** — one per Bangla layout. Unit tests:
`layouts_split_into_the_two_language_groups`,
`a_group_with_nothing_in_it_is_not_offered`,
`every_layout_lands_in_exactly_one_group`. Gates: 237 tests pass, `fmt` clean,
`clippy -D warnings` clean, `--report` still nine controls, the dialog's render
unchanged.
## R-D55: The dialog is Fluent Light, drawn by `std-widgets`, with the 35 approved fields

**Decision.** The Settings dialog is the **Fluent Light (Windows 11)** design:
**604×434** in `ui/settings.slint` — the size the prototype's own DOM
produces — as a 1 px `#dcdcdc` card with an 8 px radius: a 30 px title bar, a
10+28+8 banner, a split fixed at **312 px** (a 152 px navigation card with a 3 px
accent pill beside a scrolling page area), a 10+24+10 footer with 74×24
Ok / Cancel / Apply, floating-legend group boxes, and the 0–255 transparency
slider. `build.rs` compiles this file with the
**`fluent-light`** style. The Top Bar keeps `fluent`, because it draws its own
vector artwork and only its menus use the toolkit.

**The option set is now exactly the prototype's.** `AvroSettingsState` has the 35
fields named in the approved plan: General 6, Interface 3, Global Hotkeys 5,
Locale/Language 2, Avro Phonetic 7, Fixed Layouts 5, Global Output 7. The 19 fields
that were not named — startup wizard, app theme, layout viewer and hint settings,
notification toggles, ANSI encoding selector, caret/dictionary extras, snap and
always-on-top — are removed from the dialog, the state, persistence, the shell
bridge and the tests. The 5 hotkey lists remain.

**Persistence stays in `settings.json`.** The file remains
`%APPDATA%\Avro\settings.json`; the `dialog` object is written with exactly the
35 fields, while `topbar` and other keys outside it are kept. `load` still accepts
old names, old string choices, and the old 0–100 transparency, mapping them to
the new indices and 0–255 range. Unknown fields are ignored, and one bad field
costs only that field. Its 0–255 transparency maps to the Top Bar's existing
0–100 API.

**Callbacks follow the prototype's shape:** `apply-settings` (push to the bar and
save), `ok-clicked` (close), `cancel-clicked` (restore the last saved options and
close), `close-requested`, plus `install-locale` and
`edit-autocorrect`, which a shell binds when those windows exist. `Cancel` and the
window's own close now hide the dialog, where the old file had a single
`cancel-dialog`.

**A separate repair, recorded because it changed the tree.** Commit `e5dc450
(style(ui): update default artwork)` moved the Top Bar's ten SVGs from
`ui/images/*.svg` into `ui/images/Default/*.svg` and redrew them, but left
`topbar.slint`'s `@image-url("images/…")` paths pointing at the old location — so
the crate did not compile, and the directive forbids changing the Top Bar's UI.
The repair is the smallest one that keeps both: the **ten image URLs** now read
`images/Default/…` and nothing else in the file changed
(`git diff --numstat` = 10 insertions, 10 deletions, all `image-url` lines). The
Top Bar's own controls, rectangles, hit areas and state machine are untouched, and
it again reports nine controls with nine pictures. The alternative — copying the
files back to `ui/images/` — was rejected because it would leave duplicate art and
ignore the reorganisation the commit intended.

**How the geometry was pinned to the running prototype.** The showcase app on
`localhost:3000` renders the same Fluent dialog in React/Tailwind, and its source
is the specification: `max-w-[604px]`, `h-[30px]` title bar, `px-3.5 pt-2.5 pb-2`
banner with a 28 px `rounded-full` gear, `px-3 flex gap-2.5 h-[312px]` split, a
`w-[152px]` sidebar with `p-1.5` and `space-y-0.5`, `74×24` footer buttons in
`px-3.5 py-2.5`. Two Slint details had to be handled to land on the same pixels:
a **border does not inset a Slint container**, so the content layout is offset by
the card's 1 px by hand; and **a layout stretches a child to the row height**, so
the gear discs are placed absolutely inside fixed-size cells (otherwise the circle
became a pill). The card's title bar also paints no background of its own, because
the clip rect is rectangular even though the card is rounded.

**What it binds.** `handle`/`ComponentHandle` imports move to the `settings`
feature only. The dialog's render is now **604×434** per page.

**What would change it.** The status line, `Install Locale`
and `Edit/Import Auto correct` are callbacks with no window behind them yet.

**Evidence.** `settings_shot` renders seven **604×434** pages. Measured against the
prototype's border-box arithmetic, on tab 0's render: the window is 604×434; the
card border reads `#dcdcdc` and all four corners are cut by the 8 px radius; the
title bar's rule is at **y=30**; the navigation card's `#fafafa` runs **x 14…163,
y 78…387** — i.e. `1 + 12` in and exactly 312 tall; the primary button's accent
block sits at **y 399…421**, the footer's 10+24+10 band; the accent gear discs are
16×16 at (11,9) and 28×28 at (15,42); and a live window measures **client
604×434**. The unit tests pin
the 36-field round trip, the exact saved key set, legacy file migration, clamping,
the window bridge, the menu mapping and the shell wiring. `--report` still lists
nine Top Bar controls, and the Top Bar source files are unchanged.

## R-D56: A window that comes back from the tray is a new window, so it is painted from scratch and dressed again

**Decision.** The **software renderer stays** — it is what keeps the process small —
and the blank windows it caused are fixed at the source instead of being worked
around. `SLINT_DESTROY_WINDOW_ON_HIDE=1` is set before the first window is created
(`main.rs`), so the backend throws the native window away when it is hidden and the
next show starts from an empty surface that is painted in full.

**Why the window came back blank.** The software renderer repaints only the dirty
parts of the frame it kept. softbuffer reports a surface's age, and a surface that
has been presented once reports "nothing new" for ever after — and Windows never
sends the app an "occluded" event, so the renderer is never told to start over. The
window came back with the stale cache and nothing else: white. The switch is the
backend's own answer to the same problem, and it covers the dialog too, which the
app does not control.

**What a new native window costs, and what is given back.** The backend keeps the
position and the size, and the core re-applies the title and the decorations, so a
window that comes back looks the same where it stands. The **level** is not kept:
the backend rebuilds the window's attributes from the defaults when it destroys a
window, and the adapter only sets the level when the level changes — so a bar that
came back was a normal window, under the other windows, instead of the floating
bar it is.

**The bar is dressed again when it comes back.** `show_bar` resets the fade state,
so the alpha is applied again — the new window has none — and the emblem's cursor
is installed again, retrying until the window exists. `topbar_transparency::apply`
now keeps `WS_EX_TOPMOST` as well as `WS_EX_LAYERED` and `WS_EX_TOOLWINDOW`, and
moves the window into the topmost band with `SetWindowPos`, because the style bits
alone do not change the z-order.

**Evidence.** The bar's own hide → show round trip, driven through the exit menu
and the tray's show message: the bar hides, the tray message brings it back, and
it comes back **at the same place** (`821,0 285×39`), **painted** (361–396 distinct
colours in the sampled region, against 1 for a blank window), **layered** and
**always on top** — measured from the live window's extended style, twice in a row.
The native window is a **new** one each time (a different handle), which is the
point: the software renderer starts from an empty surface every time. The Options
dialog, opened and closed with its own X button, likewise comes back painted on
every cycle (`626×443`, 346 distinct colours, 42 % white against 100 % when it was
blank), and its position no longer drifts. The memory stays small: **Working Set
22.4 MB, Private 6.3 MB** with the bar alone and **23.8 MB / 6.8 MB** with the
dialog, against 55–57 MB / 43.4 MB for the OpenGL build. The executable is
debug-free: the PE debug directory is zeroed and the `.pdb` sidecar deleted.

**What would change it.** A renderer that reports a fresh surface after a hide would
make the switch unnecessary; so would a backend that re-applied the window level
when it recreated a window.

## R-D57: Two Windows input backends, one `Session`, and an explicit no-double-typing arbitration table

**Decision.** The shared, platform-neutral engine stays the only translator of
keys (`avro-core::Session`), configured through `avro_config::AvroConfig` and
`Session::apply_settings`. On Windows two backends can host that same engine:
the TSF text service (`crates/avro-tsf`) and a low-level keyboard hook
(`crates/avro-hook`). `avro_hook::arbitration::decide` makes ownership an
explicit, table-tested choice from `InputBackendMode` and the focused window:

- `ForceTsf` always yields to TSF.
- `ForceLowLevelHook` handles in the hook whenever the hook is installed, and
  otherwise passes the key through untouched.
- `AutoTsfWithHookFallback` yields only when TSF is registered and loaded in
  the foreground process; it falls back to the hook for non-TSF windows and
  passes through when neither backend is available.

The hook never handles a key in a state that also yields to TSF, so a key
cannot be processed twice. Global hotkeys (`hotkey_matches` /
`global_hotkey_claims`, exact modifier matching) and Ctrl/Alt/Win shortcuts are
passed through before either backend sees them.

**Why a hook instead of making TSF universal.** TSF is unavailable or inactive
in some legacy and non-TSF hosts. The hook uses the same `Session` and `Edit`
result, translating an edit into backspace pairs followed by UTF-16
`KEYEVENTF_UNICODE` `SendInput` events, all tagged with a unique `dwExtraInfo`
value. Injected (`LLKHF_INJECTED`) and own-tagged events are ignored, so the
hook cannot re-process its own output. Its pure modules (`key`, `plan`,
`arbitration`, `store`) are platform-neutral and tested everywhere; only the
`windows` module is gated on `cfg(windows)`.

**Evidence.** `cargo test -p avro-hook` covers the decision table exhaustively
(including a check that no mode returns "handle and yield"), shortcut and
hotkey matching, hook-key decoding, injected-event filtering, `Edit` → command
planning including stateful backspace-before-insert and astral UTF-16 surrogate
pairs.

**What would change it.** A Windows host that guarantees TSF activation in every
text field would make the hook fallback unnecessary; the arbitration table
remains the switch that keeps both from translating the same key.

## R-D58: Live cross-process settings via a versioned shared-memory slot and replace-on-save

**Decision.** `settings.json` stays the source of truth and is written
atomically. Alongside it, the UI publishes a monotonically increasing
`config_version` into the named shared-memory slot `Local\AvroConfigSync` and
signals `Local\AvroConfigSyncEvent` (`crates/avro-ipc`). TSF sessions and the
hook compare their loaded store version with `avro_ipc::changed_since` when
they next see a key; a newer version reloads the store (and applies it to the
session) without restarting the host application.

`avro_config::AvroConfig` covers all seven dialog tabs and exposes
`apply_dialog` so a UI save updates only the fields the dialog owns while
preserving typed-only fields such as the fixed-layout id and fonts. The first
save bumps past the default config version rather than publishing the
default's `1`.

**Why a version and not a message payload.** Both backends already read the same
profile folder; the shared-memory slot only needs to announce "newer
configuration is on disk". Keeping the slot to a version avoids duplicating
the config parser, keeps the IPC layer dependency-light, and makes a reader
that observes a new version always find the matching file because the file is
written before the version is published.

## R-D59: Input engine mode in the settings dialog, with active backend status

**Decision.** The General tab of "Customize Avro Keyboard..." gains an
"Input engine" group with the three-way backend choice (`Auto: TSF with
Low-Level Hook fallback`, `Windows TSF only`, `Low-Level Hook only`) and a
status line naming the selected backend. The dialog state grows from 35 to 36
fields, still saved under `dialog`, and Apply/Ok writes the typed `config`
object, bumps `config_version`, publishes it through `avro-ipc`, and tells the
running Top Bar to apply the new options.

**Why in General.** The backend choice applies to the whole keyboard engine and
is the first thing a user diagnosing input problems needs to see; keeping the
status line next to the choice avoids a separate diagnostics dialog.

## R-D60: One presentation pipeline for every Avro window

**Decision.** Every user-facing window the UI opens is presented through
`avro_ui::window_presentation` (`present_avro_window` /
`present_avro_window_by_title`) instead of a bare `ShowWindow` or ad-hoc
positioning. The pipeline centers the window on a monitor's work area —
choosing the monitor of the Top Bar (or the pointer when there is no bar), so a
dialog opened from a bar on a secondary monitor stays there — then shows it,
lifts it to `HWND_TOP`, and gives it the foreground and keyboard focus. When
Windows refuses `SetForegroundWindow` from a background thread, the pipeline
attaches its input queue to the foreground thread and pulses
`HWND_TOPMOST`/`HWND_NOTOPMOST` before retrying.

The startup splash also uses the pipeline, but with `use_work_area: false`
(it centers on the whole monitor) and `force_to_foreground: false` (it must not
steal focus from the app that is starting).

The winit backend creates the native window only when the event loop runs, and
it creates it at a default cascade spot. A Slint window is therefore centered
twice: `place_slint_window` asks Slint for the centered position before the
window exists (it remembers the request until creation), and
`present_avro_window_when_ready` retries the title lookup every 30 ms for about
a second and then makes the placement exact and activates the window. Without
the first step the window is painted for a moment at the cascade spot; without
the second the position would miss the native frame.

**Why a pipeline and not per-window fixes.** Splash placement, dialog centering
on the right monitor, and the focus-stealing workaround were each fixed
separately in the past; a new window copied whichever snippet was nearest.
Slint 1.17 does not expose the native handle of a component, so a Slint window
is addressed by its `.slint` title plus the current process id, which keeps the
lookup inside this app. `Window::set_position` exists but takes Slint's client
size while Win32 centers the outer (framed) rectangle, so the API is used only
as a pre-placement hint, not as the final authority.

**Exceptions.** The Top Bar itself and anchored UI (menus, hints, tooltips,
popups) deliberately opt out: their position is the saved drag position or the
anchor they belong to. Message boxes (`external::notice` / `confirm`, the
settings conflict prompt) keep using `MessageBoxW` with an owner window,
`MB_SETFOREGROUND` and `MB_TOPMOST`, which is the modal equivalent of the same
policy.

**Evidence.** `cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace` pass; the splash, Settings (from the bar and
standalone) and the Layout Viewer were each opened on the built binary and
observed centered and focused.

**What would change it.** A Slint version that exposes the native window handle
would let the pipeline take handles directly instead of resolving them by
title, removing the title uniqueness requirement.

## R-D61: ANSI is data-driven from V1–V7 definitions, and ANSI typing runs the Unicode state machine

> **Bundling superseded by R-D63.** The definitions are no longer embedded or
> tracked: they are external local `.json` files discovered at runtime, with
> the compiled `Default` fallback when none exist. The conversion pipeline and
> the Unicode state machine decision below remain in force. The text below is
> the original record; read "bundled" as "discovered at runtime".

**Decision.** Two changes stand together.

*The definitions are bundled.* The seven ANSI encodings — `V1 (Avro & Bijoy
2003)`, `V2 (Bijoy Modern)`, `V3 (STM & Soumili)`, `V4 (Perfect Typist)`,
`V5 (SRV & Samit & TopType)`, `V6 (BanglaPedia-Lekhoni)`, `V7
(AdarshaLipi-Proshika)` — are tracked JSON documents under
`assets/ansi_mappings/`, embedded with `include_str!` and parsed by
`avro-ansi::encoding`. An `AnsiEncodingDefinition` exposes the document's
`Metadata`, `Constants`, `PreReplacements`, `FullFormReplacements`,
`PostReplacements`, `VowelRules`, `ConsonantGroups`, `RaPhalaGroups`,
`RfolaRules` and `KarCorrections`, and converts through the same
`avro-ansi::delphi` pipeline the shipped app's converter uses, so the table a
version names is the table that types. A document that leaves a `#{Macro}`
unresolved or spells a `#$XXXX` it cannot decode is refused with
`AnsiLoadError` rather than silently producing literal text.

*The selection is configuration.* `AvroConfig::output.ansi_encoding` stores the
active encoding by menu label and defaults to `V2 (Bijoy Modern)`. The Top Bar
Tools menu and the Settings dialog's Global Output page list the shipped seven
plus any imported `.json` mappings, and `Import Mapping…` validates a file,
copies it into `%APPDATA%\Avro\assets\ansi_mappings`, and selects it. Export,
Information and Delete act on the same folder. A selection writes the dialog
record, the typed `config` object and the `config_version` publication, so the
low-level hook and the TSF service reload the new table without a restart;
`AvroConfig::ansi_mapping_document` resolves a built-in label from the bundled
documents and a custom one from the profile folder.

*ANSI typing runs the Unicode state machine.* `OutputMode::Ansi` no longer
changes what a key means: auto vowel forming (`্` + `া` → `আ`), conjuncts
(`হ্ম`, `ম্ম`, `দ্দ`), the double hasanta (`্` + `্` → ZWNJ) and every other rule
execute exactly as they do in Unicode, and the canonical text is converted only
at the output boundary. This is what the original keyboard, Borno and Kontho
all do, and it is why one engine now serves both modes.

**The one typing exception.** A pre-base kar (`ি`, `ে`, `ৈ`) typed in ANSI after
existing text stays at the caret as a pending kar for the next consonant; it
does not pull backwards over the consonant already typed. `চির` then `ি` leaves
the kar at the caret, and `দ` + `ন` complete `চিরদিন` in typewriter order. A
kar pressed right after a hasanta is *not* this exception: `্` + `া` still forms
`আ`.

**Why.** The shipped app has no compiled-in version — `uAnsiEngineManager`
parses a file and the converter's whole table becomes that file's — but it also
ships those files with the product, so a keyboard that only knows a built-in
table types the wrong glyphs the moment the user picks V3 or V6. Bundling the
definitions keeps the "a version is a file" model without asking a user to
install a second application to get it. The typing change follows from the
same principle as R-D3: Unicode is the model, ANSI is a rendering of it, so the
grammar must not fork. Backward kar binding in ANSI was a rendering artefact of
an 8-bit font, and it made `চির` + `ি` produce `চিরি` — a different word than
the one typed.

**What it binds.** `avro-ansi::to_ansi(…, V1 … V7)` now converts from the
bundled document instead of reporting `MappingFileNeeded`. The corpus cases
whose Delphi capture recorded the backward kar swap (`c003103`, `c003105`,
`c005302` and the rest of the modern ANSI block) were re-captured to the
append-at-caret stream; the old-style engine, whose kar is already ink before
its consonant, was unaffected and its 22 scripts still match. The per-version
captures remain private (R-D21), but the definitions no longer do.

**Evidence.** `tests/encoding.rs` parses all seven documents and pins V2's,
V1's and V6's glyphs (`আ` → `Av`, `হ্ম` → `þ`, `চিরদিন` → `` wPiw`b ``,
`দ্দ` → `Ï` under V1/V2 and `ó` under V6). `tests/unicode_hasanta_ansi.rs`
holds the pipeline to `test_ansi_pipeline_auto_vowel_aa`,
`test_ansi_pipeline_conjunct_hm`, `…_mm`, `…_dd`,
`test_ansi_pipeline_double_hasanta_zwnj` and `test_ansi_no_backward_kar_swap`,
and `cargo test --workspace` plus `cargo clippy --workspace --all-targets --
-D warnings` are the gate.

**What would change it.** An encoding whose rules cannot be expressed as the
existing staged pipeline would need a real rule interpreter instead of the
`Mapping` tables; a user-facing ANSI font that renders logical Unicode order
directly would retire the pre-base-kar exception altogether.

**The studio layouts follow `typing_style` too (R-D62).** The shipped layouts
are prototype-layout-studio JSON documents, so they route to
`StudioFixedEngine`, not to `ModernEngine`/`OldEngine`. That engine now stores
the session's `TypingStyle` and branches the pre-base kar rule on it: in
`FullOldStyle` every `ি`/`ে`/`ৈ` is held strictly forward at the caret and
appended after the consonant that follows (`চির` + `ি` + `দ` = `চিরদি`, never
`চি রি`), and in Unicode the same rule keeps an independent vowel in front of
the held kar. Modern style keeps its original studio reordering untouched.

## R-D63: ANSI mapping definitions are external runtime-discovered assets, with a compiled `Default` fallback

**Decision.** The ANSI mapping definitions are proprietary external `.json`
files, the way the original Avro-Dev keeps its ANSI assets: they are never
tracked in git and never compiled in as menu entries. `include_str!` is gone
from `avro-ansi::encoding`; the only ANSI table carried in the binary is the
fallback definition behind `Default`. Two functions replace it:

- `avro-ansi::encoding::load_ansi_encoding_from_path(path)` reads and parses
  one file from disk (a missing or malformed file is an `AnsiLoadError`, never
  a panic);
- `avro-ansi::encoding::fallback_encoding()` returns the compiled **ANSI V2
  (Bijoy Modern)** definition: `fallback_data.rs` carries the attached V2 JSON
  and parses it through the same pipeline as an external file. Its metadata is
  `ANSI V2 (Bijoy Modern)` / version `2.1` / `SutonnyMJ`, and V2-only values
  such as `ম্ন` → `¤œ` and `ণ্ড` → `Ð` distinguish it from V1 (`æ` / `Ê`). It
  is used when no mapping file is installed.

`avro-config::ansi_mappings` is the single filesystem owner. At startup or when
a menu opens it scans, in priority order: `AVRO_ANSI_MAPPINGS` when set,
`%APPDATA%\Avro\assets\ansi_mappings` (where `Import Mapping…` writes),
`assets\ansi_mappings` and `mappings` beside the executable (and under the
current directory when running from a checkout), then the legacy folders
(`AVRO_ANSI_DIR`, `%PROGRAMDATA%\Avro Keyboard\AnsiMapping`,
`%APPDATA%\Avro\AnsiMapping`). Every valid `.json` file found becomes a menu
row named by its file stem; invalid files are skipped; a duplicate label is
taken from the first folder. The menu has **no static list**: if three files
exist, three rows appear; if seven exist, seven appear; **no `Default` row is
shown while any file exists**.

When no valid mapping file is found anywhere, the menu shows exactly one row,
`Default`. Selecting it, or having a saved label that matches no discovered
file, resolves to `fallback_encoding()` — the compiled ANSI V2 (Bijoy Modern)
table — so a fresh clone or an empty package still types ANSI correctly. `Default` is
a reserved label: a file named `Default.json` is skipped at discovery and
refused at import.

The selection is persisted in `AvroConfig::output.ansi_encoding` (default
`Default`). The old `ansi_encoding_index` field and the static
`BUILTIN_ANSI_ENCODINGS`/`ANSI_ENCODINGS` arrays are removed: indexes only
mean something within the current discovered list, so a saved label is matched
against what is on disk now and falls back to `Default` when it is gone.
`AvroConfig::ansi_mapping_document()` returns the matching file's JSON, or
`None` for `Default`/no match; `AvroConfig::ansi_encoding_definition()` returns
the parsed definition or `fallback_encoding()`. The hook and TSF sessions
already treat `None` as the built-in table, and the Top Bar and Settings dialog
list the discovered labels through `ansi_mapping_labels`.

**Why.** The mapping tables are proprietary and must not be published in a
public repository, nor hardcoded in the executable where no user could supply
their own. Discovery keeps the picker honest: it shows what is actually
installed instead of a fixed V1–V7 list whose files might not exist, and the
compiled `Default` table guarantees ANSI output still works on an empty
machine.

**What it binds.** README, `docs/PARITY.md` and `plan.md` no longer say the
definitions are bundled or tracked; `.gitignore` ignores
`assets/ansi_mappings/` and any `V1` … `V7` file; the per-version captures stay
private as before (R-D21). Tests use explicit temporary mapping folders or
stand down when no local V1–V7 files are present, so `cargo test --workspace`
passes on a clean clone with the `Default` fallback alone.

**Evidence.** `crates/avro-config/src/ansi_mappings.rs` tests cover an empty
folder (single `Default` row, compiled V2 fallback converts `আ` → `Av`,
`ম্ন` → `¤œ` and `চিরদিন` → `` wPiw`b ``), a folder with files (only those file stems appear, no
`Default`), discovery order/deduplication, import/export/delete, and the
reserved `Default` name. `crates/avro-ansi/tests/encoding.rs` covers
`load_ansi_encoding_from_path`, a missing/malformed file, and the compiled
fallback; the optional V1/V2/V6 load tests read local files when present.
`avro-ui` `shell_options`/`settings_file` tests drive the dynamic menu labels;
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D
warnings` and `cargo test --workspace` are the gate.

**What would change it.** If the proprietary definitions were formally licensed
for redistribution, bundling them again would be a separate decision reversing
R-D63; if users needed a per-file picker across dozens of tables, a submenu
with search would replace the flat discovered list.
