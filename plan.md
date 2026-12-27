# Remaining work — an instruction plan

This file is the hand-off brief for the rest of the project. It is written for
an AI or developer who has **not** been in the previous conversations, so it
states the constraints, the verified starting point, and one work package (WP)
at a time with the files to touch, the steps, and the acceptance criteria.

Read `README.md`, `docs/DECISIONS.md` and `docs/PARITY.md` before the first
commit. Where this file and those documents disagree, the documents win on
*policy* and this file wins on *what is left to do*.

---

## 1. What the project is

A Rust rewrite of the Windows Avro Keyboard (Bengali). One platform-neutral
engine (`avro-core`) shared by native input shells: Windows TSF, macOS
InputMethodKit, Linux IBus/Fcitx5.

The engine boundary is two types:

```text
shell ── KeyEvent ──▶ avro-core ── Edit ──▶ shell
```

* `KeyEvent` — `vk: u32`, `ch: Option<char>`, `Modifiers`, `Phase` (`Down` /
  `Up` / `Test`).
* `Edit` — `erase: u32` (**UTF-16 code units**), `insert: String`,
  `commit: bool`, `composing: bool`, `swallow: bool`.
* Exactly one `Edit` per key event. A key that changes nothing is
  `Edit::noop()`; a key the engine consumes without changing the document is
  `Edit::swallow()`; a key whose text the **host** should insert is
  `Edit::noop()` (never "press backspace N times" — always "replace this
  range").

Current state: **Phase 0/1 done**. The fixed-layout engines (modern and old
style, Unicode and ANSI) are ported and gated on a 729-case Delphi-captured
corpus. Everything below Phase 1 is a stub. **Nothing is published; there is no
release, no DLL and no installable IME yet.**

---

## 2. Binding rules (do not break these)

1. **`avro-core` stays pure.** `#![forbid(unsafe_code)]`, no OS crate, no I/O,
   no async, no threads, no logging, no clock. It is deterministic: the same
   events produce the same edits.
2. **No GPL code, ever.** `deny.toml` has an allow-list (MPL-2.0, MIT,
   Apache-2.0, BSD, ISC, Unicode, Zlib). Adding a dependency means checking its
   licence *before* writing code around it; a GPL dependency would force the
   whole binary to GPL.
3. **The parity gate is the Delphi oracle** (`R-D5`). Green does not mean
   correct: a `"source":"hand"` case is a plan expectation, not an observation.
   Never present a green corpus as evidence that an unported or half-ported
   behaviour works. New behaviour needs `"source":"delphi"` cases before it can
   be called done.
4. **The ANSI definitions are external and untracked; their captures are
   private too** (`R-D21`, `R-D63`). The `Ansi V1` … `Ansi V7` definitions are
   proprietary local `.json` files discovered at runtime from
   `%APPDATA%\Avro\assets\ansi_mappings`, the executable's mapping folders and
   the legacy folders; they are never tracked and never compiled in as menu
   entries (only the V2 values behind the `Default` fallback live in the
   binary). When no file is found the menu shows a single `Default` row backed
   by that compiled ANSI V2 (Bijoy Modern) table. Everything derived from them also stays local:
   `oracle/capture/converted.15.v*.tsv`,
   `oracle/capture/edits.*.versions.v*.tsv` and `tests/corpus-versions/`.
   `.gitignore`, `tests/mapping_files.rs`, `.githooks/pre-push` and
   `.github/workflows/private-mapping.yml` enforce it — do not weaken them, do
   not add a mapping or capture to a commit with `git add -f`, and make sure
   every test you add stands down when those files are absent (a fresh clone
   must pass using the compiled `Default` fallback).
5. **Commits**: Conventional Commits (`feat(ansi): …`, `fix(core): …`), one
   logical change per commit, no AI attribution, no `Co-Authored-By`, no
   "Generated with". Explain *why* in the body when the diff does not.
6. **Every WP ends green** on the full gate below, and updates the documents it
   invalidates (`README.md` status, `docs/PARITY.md` rows, `docs/DECISIONS.md`
   for anything a reader could not infer from the code).
7. **Do not introduce a shell dependency into `avro-core`** to make a shell's
   life easier; extend the boundary instead (`R-D8` allows new methods when
   documented).

### The gate

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -q -p avro-cli -- corpus validate tests/corpus
cargo run -q -p avro-cli -- corpus run tests/corpus --compare delphi
cargo deny check
cargo audit
cargo check --workspace --target i686-pc-windows-msvc
```

Expected today: fmt clean, clippy clean, all tests pass, **729 corpus cases,
729 matched, 0 mismatched**, deny ok, audit 0 errors, i686 check ok.

On a machine without the Visual Studio C++ build tools, run the local tests with
the self-contained GNU toolchain instead of editing `rust-toolchain.toml`:

```bash
RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu cargo test --workspace
```

`cargo deny -q` silently does nothing useful — always `cargo deny check`.

---

## 3. Verified starting point (2026-12-02)

| Path | State |
| --- | --- |
| `crates/avro-core` | Real `ModernEngine` + `OldEngine`, `KeyEvent`/`Edit` boundary, `TypingSettings`, `AnsiMapping`, `dispatch::route`. **No phonetic engine yet.** |
| `crates/avro-ansi` | Delphi `UnicodeToBijoy2000` port + `Mapping` loader (built-in table and external runtime-loaded V1–V7 definitions), rule stages, `encoding` with `load_ansi_encoding_from_path` and the compiled `fallback_encoding()` (`R-D61`, `R-D63`). 239/239 × 7 versions; the definitions and per-version captures stay owner-machine only. |
| `crates/avro-layout` | JSON layout reader (`serde_json`), key-name resolution, `Layout`, `LayoutId`, `TypingStyle`. The legacy XML reader is gone. |
| `crates/avro-phonetic` | Wrapper over `rupantor::avro::AvroPhonetic`: `translate(&str) -> String`. Non-ASCII passes through (rupantor 0.3 panics on multi-byte input). |
| `crates/avro-dict` | `suggest`, `stem`, `to_phonetic` over `upodesh`/`mul`/`dhoni`. No user dictionary, no autocorrect, no ranking. |
| `crates/avro-ffi` | **Only** `avro_abi_version()`. No `crate-type = ["cdylib"]`, no engine handle, no edit marshalling. |
| `crates/avro-cli` | `corpus validate`, `corpus run` (`--report-only`, `--compare`, `--ansi-mapping`), `oracle import`. No interactive typing. |
| `crates/avro-tsf` | Stub: `PHASE = 2`, `PLATFORM = "windows"`, re-exports `ABI_VERSION`. No COM, no exports. |
| `crates/avro-ui` | Stub: `PHASE = 3`, emoji lookup (the `emojicon` tables). No widget. |
| `crates/avro-ibus`, `avro-fcitx5`, `avro-macos` | Stubs: `PHASE = 4`. |
| `tests/corpus/` (729 cases) | In the gate, `--compare delphi` green. |
| `tests/corpus-phonetic/` | Hand cases, **outside** the gate (no phonetic engine to run them). |
| `tests/fixtures/*.layout.json` | 7 shipped layouts; `avro-jatiyo` is an alias of `national-jatiya`. A layout without a fixture is an error, not a skip. |
| CI | `.github/workflows/private-mapping.yml` only (private-path check). No build/test workflow yet. |

### Known gaps found while writing this plan (fix them inside the WPs below)

* `Engine` has no `set_settings`/`settings`, `set_keyboard_mode`, or
  `set_full_old_style`: the concrete engines have `set_settings`, but a shell
  holding a `Box<dyn Engine>` cannot reach it. `dispatch::KeyboardMode` exists
  and is used by nothing.
* The phonetic route (`dispatch::route` → `EngineRoute::Phonetic`) has no engine
  behind it, so `corpus run` cannot touch `avrophonetic*`.
* `avro-layout::load_json` is unimplemented (App. B JSON schema).
* There is no CI running the gate; a red `main` would go unnoticed today.

---

## 4. Work packages

Ordered. Each WP is one branch and one review-friendly commit series. Do not
start a WP whose prerequisites are not green.

### WP-01 — CI for the gate (do this first)

**Goal**: the gate runs on every push/PR so the later WPs cannot land red.

Steps
1. `.github/workflows/ci.yml`: matrix `ubuntu-latest`, `windows-latest`,
   `macos-latest`; steps `cargo fmt --all -- --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace`.
2. A Linux-only job for `cargo deny check` and `cargo audit`
   (`cargo install cargo-deny cargo-audit --locked` or `taiki-e/install-action`).
3. A job for `cargo run -q -p avro-cli -- corpus run tests/corpus --compare
   delphi` (no `AVRO_ASSETS`, no mapping files: the built-in table is what this
   corpus tests).
4. Windows job also builds the 32-bit target:
   `cargo check --workspace --target i686-pc-windows-msvc`
   (`rustup target add i686-pc-windows-msvc`).
5. Keep `.github/workflows/private-mapping.yml` untouched.

Acceptance: all workflows green on a push to a branch; the private-path job
still green; a deliberately broken test on a scratch branch turns `ci` red (try
it, then revert).

### WP-02 — Complete the C ABI (`avro-ffi`)

**Goal**: a shell can drive the engine through C without linking Rust types.
Prerequisite for WP-03, WP-09…WP-12.

Steps
1. `crates/avro-ffi/Cargo.toml`: `[lib] crate-type = ["rlib", "cdylib", "staticlib"]`.
2. Handles: `avro_engine_new(layout_id: *const c_char) -> *mut AvroEngine`,
   `avro_engine_free`, plus `avro_engine_key(engine, event: AvroKeyEvent) ->
   AvroEdit`, `avro_engine_reset`, `avro_engine_set_layout`,
   `avro_engine_set_mode`, `avro_engine_set_settings`,
   `avro_engine_set_keyboard_mode`, `avro_engine_set_ansi_mapping_json(engine,
   ptr, len)` (the **text** of a mapping file, not a path — the library does no
   I/O).
3. `AvroEdit` is a by-value struct the caller owns: `erase: u32`,
   `insert: *mut c_char` (owned by the engine until `avro_edit_free`, or a
   caller-owned buffer + `avro_engine_read_insert`; pick one and document it),
   `commit: u8`, `composing: u8`, `swallow: u8`. No `String`, no `Vec`, no trait
   object in any signature.
4. Every entry point: `extern "C"`, `catch_unwind` inside, panic → documented
   error code, never an unwind into the host. Null checks on every pointer.
   Bump `ABI_VERSION` and state the compatibility rule (a shell refuses to load
   a mismatch).
5. Settings and mode structs as `#[repr(C)]` with explicit padding; a
   `size`/`abi_version` field so a newer shell can detect an older library.
6. Tests: create → key → read edit → free; a NULL/invalid pointer returns the
   documented error; a panic inside a fake engine is caught (a `#[cfg(test)]`
   engine that panics); UTF-8 round-trip of the insert string; a mapping file
   supplied as JSON text works (use a tiny synthetic mapping, **not** a shipped
   file).

Acceptance: gate green; `cargo build -p avro-ffi --release` produces
`avro_ffi.dll` on Windows; a C smoke test in `crates/avro-ffi/tests/` (or a
`build.rs`-built C fixture) calls version → new → key → free.

### WP-03 — Engine builder facade (make the trait usable by shells)

**Goal**: a shell can select style/layout/settings without knowing the concrete
engines.

Steps
1. Add to `avro-core` a `Session`/`EngineSet` type (name your choice, document
   it in `R-D8`-style) that owns the active engine: layout id → route
   (`dispatch::route`) → `ModernEngine` / `OldEngine` / phonetic (WP-04).
2. Route `set_settings`, `set_keyboard_mode`
   (`dispatch::KeyboardMode`), `set_full_old_style`, `set_ansi_mapping`,
   `set_mode`, `set_layout`, `reset` through it. Changing layout or the
   old-style setting rebuilds the engine and resets the session (a layout
   switch is a new word — this is already the rule for a mapping switch).
3. `KeyboardMode::SysDefault` must return `Edit::noop()` for every key (the host
   types); `Bangla` routes normally.
4. Tests: settings visible through the facade; toggling mode twice restores
   behaviour; switching layout mid-word resets; mapping switch resets.

Acceptance: gate green, docs updated; no `unsafe`, no I/O in the new code.

### WP-04 — Phonetic engine (`PhoneticEngine`)

**Goal**: `avrophonetic*` types Bengali, with the edit stream (not just the final
string) matching Avro.

Steps
1. New `crates/avro-core/src/phonetic_engine.rs` (name it as `R-D16` does for
   the other two): a word buffer, `avro_phonetic::translate` for the composed
   text, and the *stateful* parts that `rupantor` does not model — commit
   boundaries, `DeadKey`, backspace cancelling a pending dead key, space/enter
   committing, `Edit` diffing (reuse `typing::diff`, one edit per key).
2. Wire it into the facade (WP-03) for `EngineRoute::Phonetic`.
3. `tests/corpus-phonetic/` moves into the gate **only** with `"source":"delphi"`
   cases captured from the Delphi harness
   (`oracle/AvroOracle.exe <layout> modern <keys.tsv> <edits.tsv> unicode`).
   Hand cases can join as `"source":"hand"`, but under `R-D5` they prove
   nothing; say so in `docs/PARITY.md` until captures exist.
4. Dictionary suggestions are **not** this WP: the engine returns text, the
   shell asks `avro_dict::suggest` for candidates (keep `avro-core` free of a
   UI concept).
5. `tests/corpus/SCHEMA.md` and `tests/corpus-phonetic/README.md` must be
   updated when the directory moves.

Acceptance: gate green; `corpus run tests/corpus-phonetic --compare delphi`
green **only** when captures exist (stand down otherwise, as
`tests/mapping_files.rs` does); `docs/PARITY.md` gains the phonetic rows.

### WP-05 — Parity depth (fixed layouts)

**Goal**: close the "Still open" list in `docs/PARITY.md`.

Steps
1. Extend the oracle key fixtures so blocks 18 and 21 use **every** shifted and
   AltGr key each layout defines, not one or two (`oracle/capture/keys.*.tsv`,
   `oracle/README.md` explains the harness).
2. Add cases for Shift+AltGr on punctuation keys where the layout files define
   no glyph.
3. Widen keymap breadth: number row, numpad, AltGr and Shift per layout, so
   every `(virtual key, suffix)` in `R-D12`'s model is exercised at least once.
4. Import the captures with `avro-cli oracle import`, keep the corpus under
   `tests/corpus/` (public — these contain no mapping-file output).
5. Update `docs/PARITY.md` (the "Still open" section shrinks; never delete a row
   without replacing it with the case that covers it).

Acceptance: gate green, case count grows, `--compare delphi` 0 mismatched; any
behaviour that cannot be captured is listed with the reason, not silently
dropped.

**Prerequisite**: the Delphi oracle binary and a Windows machine; if they are
not available, do WP-06…WP-08 first and leave this open (say so, do not
substitute hand cases for captures).

### WP-06 — JSON layout fixtures (`avro-layout::load_json`)

**Goal**: implement plan Appendix B, the format that replaces the shipped XML.

Steps: parse with `serde`/`serde_json` (already in the workspace dependency
graph), map into `Layout`/`keymap` types, return `LayoutError` variants with the
path of the bad field; keep the XML reader working (both formats stay
first-class until the app ships JSON). Tests: one fixture per shipped layout
converted, round-trip of every key, an error case per field.

Acceptance: gate green; XML reader unchanged; `R-D11`/`R-D18` updated.

### WP-07 — Windows TSF shell (`avro-tsf`, Phase 2) — the "you can type" WP

**Goal**: an installable IME: type Bengali in Notepad, Word and a browser.

Prerequisites: WP-01, WP-02, WP-03, WP-04 (the phonetic layout is the default).

Steps
1. Dependency: `windows` (windows-rs, MIT/Apache-2.0) behind
   `[target.'cfg(windows)'.dependencies]`. Keep every COM call inside
   `avro-tsf`; `avro-core` stays pure.
2. Exports in a `.def` (or `#[unsafe(export_name)]`): `DllGetClassObject`,
   `DllCanUnloadNow`, `DllRegisterServer`, `DllUnregisterServer`. Registration
   writes the CLSID, the language profile (bn-BD, `0x0845`), the description
   and the icon, and calls `ITfInputProcessorProfiles::AddLanguageProfile`;
   unregistration removes them. A GUID per build, documented in the source.
3. Class factory + `ITfTextInputProcessorEx` (`ActivateEx`/`Deactivate`), and
   the sinks: `ITfKeyEventSink` (`OnTestKeyDown`, `OnKeyDown`,
   `OnTestKeyUp`, `OnKeyUp`, `OnPreservedKey`),
   `ITfThreadMgrEventSink`/`ITfThreadFocusSink` (focus loss → `reset`),
   `ITfCompositionSink` (host ends the composition).
4. Translate `WM_KEYDOWN` (`wParam`, `lParam`, `GetKeyboardState`, dead keys)
   into `KeyEvent` — virtual key, produced character (`ToUnicodeEx`), modifiers,
   `Phase::Test` for the test calls. `OnTestKeyDown` must not mutate: answer from
   a non-mutating path (add `KeyEvent`/engine support if needed, `Phase::Test`
   must stay a no-op).
5. Apply `Edit`: `ITfRange::SetText` for `insert`, `ShiftStart`+`SetText("")` for
   `erase` (erase is UTF-16 code units — do not recompute it), composition
   start/end from `composing`/`commit`, `swallow == false` means return `FALSE`
   so the host also processes the key.
6. Mode toggle (Ctrl+Alt+B or the app's key), on/off (`KeyboardMode`),
   `TypingSettings` and layout selection from the user's settings; hotkeys
   registered as preserved keys.
7. `unsafe` is allowed **only here**, every block with a `// SAFETY:` note
   saying why the pointers/handles live. No `unsafe` in `avro-core`.
8. Tests: unit tests for the pure parts (VK/character mapping, edit → range
   plan); a Windows-only integration harness that instantiates the engine the
   way the shell does and replays a corpus case end-to-end; manual checklist in
   `crates/avro-tsf/README.md` (Notepad, Word, Chrome, focus switch, Caps Lock,
   numpad, dead keys, 32-bit and 64-bit hosts).
9. Packaging: a `cargo build --release` DLL plus an installer script
   (`regsvr32`-style docs), and a note that both x64 and x86 builds are needed
   for 32-bit hosts (`i686-pc-windows-msvc` is already in the gate).

Acceptance: gate green; `avro_tsf.dll` builds for both targets; the manual
checklist passes for at least Notepad (Unicode) and one browser; `reset` on
focus loss leaves no stale composition; nothing in `avro-core` became unsafe or
I/O-bound.

### WP-08 — Top Bar / Settings UI (`avro-ui`, Phase 3)

Steps
1. Slint Top Bar (always on top, `R-D4`): current layout, on/off, Unicode/ANSI,
   one-click open of Settings; the widget only reads state from the engine
   facade and sends commands back.
2. Tauri v2 Settings: layout picker, the five `TypingSettings`, ANSI encoding
   picker (dynamically discovered `.json` mapping files from the local mapping
   folders, or a single `Default` row for the compiled fallback — `R-D63` —
   selected through `avro_config::output.ansi_encoding`), and a
   font/encoding preview.
3. Converter window: `AnsiMapping::convert` on a text box, with a warning that
   the result needs a legacy font.
4. Emoji picker: use the existing `avro_ui::emoji` lookups.
5. Settings storage is the shell's job (a JSON file in `%APPDATA%`), validated
   into `TypingSettings`; `avro-core` never reads a file.

Acceptance: gate green (UI crates under `cfg` for the platforms they build on);
docs describe the settings keys.

### WP-09 — Linux IBus (`avro-ibus`, Phase 4)

A thin C shim implementing `IBusEngine` over the `avro-ffi` C ABI (preferred
over binding GObject from Rust — decide and record it), plus the component XML,
`delete_surrounding_text` for `erase`, `commit_text`/`update_preedit_text` from
`Edit`, and an `ibus-daemon` manual test. Tests: the shim's pure mapping in C or
a Rust harness against the same ABI calls.

### WP-10 — Linux Fcitx5 (`avro-fcitx5`, Phase 4)

A C++ addon over the same C ABI, `commitString`/`setPreedit` from `Edit`, an
`addon.conf`/`inputmethod.conf`, and a manual `fcitx5` test.

### WP-11 — macOS (`avro-macos`, Phase 4)

UniFFI surface over the engine (generate the Swift bindings and the C header),
a Swift `IMKInputController` shell mapping `Edit` to `setMarkedText`/
`insertText`, an `.inputmethod` bundle, and a manual test in TextEdit.

### WP-12 — Documentation and release hygiene

1. `README.md`: replace the Phase 0/1 status paragraph as each WP lands; keep
   the "What is NOT in this repo" list honest.
2. `docs/DECISIONS.md`: one entry per new decision (facade shape, FFI owning
   rules, phonetic `DeadKey` handling, TSF preserved keys, IBus shim choice).
3. `docs/PARITY.md`: every row either **done** with its `delphi` cases or
   explicitly open with the reason.
4. Bump `version` from `0.0.0` to `0.1.0` only when there is an installable
   shell, and say in the tag what works on which platform.
5. `.gitattributes` for `*.toml`, `*.rs`, `*.md` (`text eol=lf`) to stop the
   CRLF warnings on Windows; keep the hook file LF and `100755`.
6. Optional: MSRV policy note (`rust-version = "1.85"` today).

---

## 5. Definition of done for any WP

A WP is done when **all** of these hold:

- [ ] The full gate is green locally, and CI is green on the branch.
- [ ] New behaviour has tests, and a test that needs a private file stands down
      (passes) on a clone without it.
- [ ] A fresh clone (no `AVRO_ASSETS`, no mapping files, no captures) still
      passes `cargo test --workspace`.
- [ ] `README.md` / `docs/PARITY.md` / `docs/DECISIONS.md` say what changed.
- [ ] No `unsafe` outside `avro-tsf` (and the FFI boundary), no I/O in
      `avro-core`, no new GPL dependency, no new wildcard dependency.
- [ ] Commits are Conventional Commits, one logical change each, no AI
      attribution and no trailers.
- [ ] Nothing private was staged (`git ls-files` clean of the patterns in §2.4).

---

## 6. Traps that have already cost time

- **UTF-16 erase counts.** `Edit::erase` is UTF-16 code units, not chars and not
  bytes. A Bengali kar can be a separate unit; recomputing it in a shell breaks
  the composition.
- **One edit per key, always.** Do not batch or skip events; the corpus pins the
  edit stream, not just the final text.
- **`Phase::Test` must not mutate state.** TSF calls it before every key.
- **`swallow == false` is not "no edit".** Old style flushes a buffered kar while
  the host still inserts the delimiter.
- **A layout or mapping switch is a new word.** Reset the session; do not
  recompute the mirror.
- **`rupantor` panics on non-ASCII input** (`avro-phonetic` guards it). Do not
  feed it a paste, an existing Bengali word or mixed text without the guard.
- **`resolver = "2"` on purpose** (`R-D6`); edition 2024 defaults to 3.
- **`deny.toml` bans wildcards** — an internal dependency needs both `version`
  and `path`.
- **Windows toolchain**: MSVC needs the C++ build tools; otherwise use
  `RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu` for local runs. Do not edit
  `rust-toolchain.toml` to work around a machine.
- **Hooks**: `git config core.hooksPath .githooks` once per clone, or the
  pre-push guard does nothing.
- **The oracle lives on the owner's machine** (`oracle/AvroOracle.exe`, a Delphi
  build). Without it, WP-05 and the phonetic captures cannot be produced; report
  that instead of inventing cases.
- **`cargo deny -q` prints nothing useful**; run `cargo deny check`.

---

## 7. Explicitly out of scope

- Publishing to crates.io, signing, auto-update, telemetry, analytics.
- Copying anything from the private `Avro-Dev` repository other than the
  layout/mapping files the app ships, and even those only through
  `AVRO_ASSETS` at test time.
- Re-porting OpenBangla's phonetic grammar, dictionary or stemmer (`R-D17`).
- Adding a database, network calls, async runtimes, or a web UI.
- Changing `avro-core`'s purity for convenience.
