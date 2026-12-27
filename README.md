# avro-rust — Avro Keyboard, next-generation engine

The Rust rewrite of Avro Keyboard: one platform-neutral engine
(`avro-core`) shared by native input shells — Windows TSF, macOS
InputMethodKit, Linux IBus/Fcitx5.

This repository is in **Phase 0/1**: the workspace and the corpus plumbing are
in place, both Unicode and ANSI halves of the modern and old fixed-layout
engines are ported, and the phonetic engine is wired to OpenBangla's own Rust
grammar rather than re-ported (`docs/DECISIONS.md` R-D17, R-D25). The dictionary
is still `upodesh` behind `avro-dict`, a phonetic session now hands its shell a
ranked candidate list (`Session::suggestion`, R-D26), and nothing here is
published.

## What is in this repo

| Path | What |
| --- | --- |
| `crates/avro-layout` | Layout model, key-name resolution (`keymap`), JSON layout reader |
| `crates/avro-ansi` | Unicode → ANSI/Bijoy: the Delphi converter port and its tables |
| `crates/avro-phonetic` | Phonetic transliteration — `rupantor`'s Avro Phonetic grammar |
| `crates/avro-dict` | Dictionary and suggestion — `upodesh`'s FST word list |
| `crates/avro-core` | The engine: state machine, `KeyEvent` in, `Edit` out, no OS, no I/O; `Session` is the facade a shell holds |
| `crates/avro-ffi` | The C ABI surface (plan Appendix A): `c/avro.h`, the `cdylib`/`staticlib`, and a C smoke test |
| `crates/avro-cli` | Corpus validator/runner and oracle-capture importer |
| `crates/avro-config` | Strongly typed `AvroConfig` covering the seven settings tabs, validation, legacy dialog mapping and engine-settings conversion (`avro-core` stays I/O-free) |
| `crates/avro-ipc` | Windows shared-memory config version + event (`Local\AvroConfigSync`) for cross-process live reload |
| `crates/avro-hook` | Low-level keyboard hook fallback: pure key/plan/arbitration modules plus the Windows `WH_KEYBOARD_LL` + `SendInput` runtime |
| `crates/avro-tsf` | Windows TSF text service: key and range planning, plus the COM service, registration and installer |
| `avro-ui` | Slint UI shell: Top Bar, settings dialog, tray, splash, candidate card and the CLI UI emoji lookup |
| `crates/avro-ibus`, `avro-fcitx5`, `avro-macos` | Phase 4 stubs |
| `tests/corpus/` | Golden key-script corpus for the fixed-layout engines (see `tests/corpus/SCHEMA.md`) |
| `tests/corpus-phonetic/` | Key scripts for the phonetic engine: runnable, hand-derived, not parity evidence |
| `docs/DECISIONS.md` | The decisions the code cannot imply |
| `docs/PARITY.md` | The behaviour checklist the engine is judged against |

The parity gate is green: 1713 corpus cases, 1702 captured from the Delphi
harness, including 1344 ANSI cases across the seven layouts, both fixed-layout
styles, every shifted and AltGr key each layout defines, held modifiers, the
reph/phala tails and the kar's own glyphs and splice. Eight more cases cover the phonetic engine, which has no oracle mode:
they are hand-derived, replayed by `cargo test -p avro-cli`, and kept out of
the parity job because they prove regression rather than parity
(`docs/PARITY.md`).

A shell drives one type, `Session`: it routes a layout to the engine
`dispatch::route` picks, replays the settings, the output mode and the
`AnsiMapping` onto it, and answers `Edit::noop` for every key while
`KeyboardMode::SysDefault` is active (`docs/DECISIONS.md` R-D23). The
`Engine` trait stays a key interface; the three concrete engines
(`ModernEngine`, `OldEngine`, `PhoneticEngine`) are still public for the corpus
runner and the tests.

While a phonetic word is in progress the session also answers `suggestion()`:
the transliteration, the dictionary words the typed keys can spell (ranked by
distance from it), an emoji an emoticon or shortcode stands for, a base word
with the plural or case ending the keys end in, an autocorrect entry when the
shell supplied a table, and the literal English when asked for it. That is the
candidate model Bongo's keyboard shows, minus the learned file (R-D26,
R-D27, R-D28).

The ANSI engine is data-driven, as it is in the shipped app (R-D61, R-D63).
The encoding definitions are **external proprietary `.json` files** — never
tracked in git. At runtime the encoding
menu is discovered from the local mapping folders: `assets/ansi_mappings/` or
`mappings/` next to the executable, `%APPDATA%\Avro\assets\ansi_mappings`, and
the legacy mapping folders. Only the files actually found on disk appear in the
menu; when none exist, the menu shows a single **`Default`** row that runs the
compiled ANSI V2 (Bijoy Modern) fallback table in `avro-ansi` — the only ANSI
table embedded in the binary. `avro-ansi::encoding`
parses each file (through `load_ansi_encoding_from_path`) into an
`AnsiEncodingDefinition` (`Metadata`, `Constants`, `PreReplacements`,
`FullFormReplacements`, `PostReplacements`, `VowelRules`, `ConsonantGroups`,
`RaPhalaGroups`, `RfolaRules`, `KarCorrections`) and runs the converter's
stages from it. A session picks the active encoding through
`AnsiMapping`/`Session::set_ansi_mapping`; the selection lives in
`AvroConfig::output.ansi_encoding` and defaults to `Default`.

Type with a mapping file from your local folder, or with a file of your own:

```
avro-cli corpus run tests/corpus-versions/v3 \
    --ansi-mapping "C:/…/Avro-Dev/assets/V3 (STM & Soumili).json"
```

A local mapping file is parsed without an unresolved `#$`/`#{…}` reference
(`tests/encoding.rs`), and `avro-cli --ansi-mapping` types the corpus with any
of them. The definitions and captures derived from them
(`converted.15.vN.tsv`, `tests/corpus-versions/`) are proprietary local data
and stay out of git.

ANSI typing runs the **same Unicode state machine** as Unicode mode — auto
vowel forming (`্` + `া` → `আ`), conjuncts (`হ্ম`, `ম্ম`, `দ্দ`) and double
hasanta (`্` + `্` → ZWNJ) all execute normally — and the canonical text is
converted only at the output boundary. The single typing exception is a
pre-base kar (`ি`, `ে`, `ৈ`): in ANSI it stays at the caret for the next
consonant instead of pulling backwards over the consonant already typed, so
`চির` + `ি` + `দ` + `ন` lands as `চিরদিন` (`` wPiw`b ``) in typewriter order.

## The C ABI

A native shell links `crates/avro-ffi`. The header is
[`crates/avro-ffi/c/avro.h`](crates/avro-ffi/c/avro.h); it is the only thing a
shell includes, and `crates/avro-ffi/c/tests/smoke.c` is a C program that uses
nothing else, so the header and the library are checked against each other
(`cargo test -p avro-ffi --features c-smoke`).

The shape: an opaque `avro_engine *`, one `avro_key_event` in, one `avro_edit`
out. No Rust type crosses the boundary, no buffer belongs to the library, and a
panic becomes `AVRO_STATUS_PANIC` instead of unwinding into the host. The
layout document and the ANSI mapping file arrive as *text*: the library does no
I/O, so the shell reads the file (`docs/DECISIONS.md` R-D24).

Version 3 adds the candidate list for a shell that draws a phonetic window:
`avro_engine_suggest` builds it for the word in progress and reports how many
there are and which one to highlight, `avro_engine_candidate` copies one into
the caller's buffer, and `avro_engine_phonetic_text` copies the
transliteration. Every key call drops the list, so the shell asks again when
the window repaints.

The ANSI mapping definitions are **not tracked** (R-D21, R-D63): the
proprietary `.json` files live in local mapping folders only. `.gitignore`
keeps any copy out of a commit, `no_private_mapping_file_lives_in_this_repository`
(`tests/mapping_files.rs`) fails if one appears in the tree, and
`no_private_mapping_output_is_tracked` fails if a capture derived from one is
ever staged. Tests that read local V1–V7 files or per-version captures take
them from a local mapping folder, the app checkout, or `AVRO_ASSETS`, and stand
down when they are absent. A clone that wants the same wall before a push runs
`git config core.hooksPath .githooks` once: `.githooks/pre-push` refuses any
commit that carries a mapping file or a capture, including one added with
`git add -f`.

## What is NOT in this repo

- **Hand-written phonetic and dictionary logic.** `ModernEngine` / `OldEngine`
  implement the Unicode and ANSI fixed-layout rules here, including the
  `UnicodeToBijoy2000` converter and the old engine's ANSI visual stream.
  The transliteration grammar behind the phonetic engine and the word list
  behind the dictionary are OpenBangla's crates, not new ports; the code here is
  the word, the key handling and the edit around them. `StubEngine` remains for
  shells not wired yet. What is still open is listed in `docs/PARITY.md`.
- **Any shell.** No TSF DLL, no IMK bundle, no IBus engine.
- **The ANSI mapping files (`V1` … `V7`) and per-version capture output** — the
  definitions are proprietary local `.json` assets discovered at runtime
  (R-D21, R-D63), and a capture taken with one names its glyphs, so
  `converted.15.vN.tsv`, `edits.*.versions.vN.tsv` and
  `tests/corpus-versions/` stay local too. Only the parser and the embedded V2
  (Bijoy Modern) values behind the compiled `Default` fallback table are in
  this repository.
- **Anything from the private `Avro-Dev` repository** — no `keys/`, no
  `Secrets/`, no `AvroEncoEngine/`, no maintainer tooling.

## Build and test

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p avro-cli -- corpus validate tests/corpus tests/corpus-phonetic
cargo run -p avro-cli -- corpus run tests/corpus --compare delphi
```

The release package is built by `scripts/package-release.ps1`:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1
```

It writes `dist/Avro Keyboard.exe` (the single entry point: Top Bar, tray,
dedicated low-level typing-hook thread, lazy Settings dialog, in-process Layout
Viewer and TSF registration helper) and the single `dist/avro_tsf.dll` beside
it. The internal flags are `--settings [page]`, `--layout-viewer [layout]`,
`--install-tsf` and `--uninstall-tsf`. A later `--settings` or
`--layout-viewer` launch forwards to the running host and exits; it never
starts a second host PID. See
[`docs/SINGLE_PROCESS_ARCHITECTURE.md`](docs/SINGLE_PROCESS_ARCHITECTURE.md)
for the thread model, window-style contract and verification script.

For the active-typing memory pass (bounded candidate lists, drop-oldest event
queue, immediate glyph/surface release with a short popup-shell grace and
periodic asynchronous working-set trimming),
see [`docs/TYPING_MEMORY_OPTIMIZATION.md`](docs/TYPING_MEMORY_OPTIMIZATION.md).
The release benchmark is:

```powershell
cargo run --release -p avro-ui --features topbar,settings --example typing_memory_bench -- --words 80
```

Windows note: the default `x86_64-pc-windows-msvc` toolchain needs the Visual
Studio C++ build tools for linking. Without them, either install the build
tools or use the self-contained GNU toolchain for local runs:

```bash
RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu cargo test --workspace
```

`rust-toolchain.toml` deliberately stays on `stable` so that CI and other
platforms resolve their own host toolchain.

`.github/workflows/gates.yml` runs the same gate: fmt and clippy, the tests on
Linux, Windows and macOS, the corpus differential (`--compare delphi`, not
report-only), deny and audit, and a build matrix that includes a 32-bit
Windows check. The corpus is the parity gate, so a red corpus job is a port
bug, not a flaky test (`docs/DECISIONS.md` R-D22). The corpus typed with a
private mapping version (R-D21) stays a local run, because its inputs are not
in this repository.

## Licence

MPL-2.0 (`LICENSE`). No GPL-3.0 or unlicensed code may be copied into this
repository; `deny.toml` enforces the dependency side of that rule. Reference
projects and what each one may be used for are listed in plan §2.2.
