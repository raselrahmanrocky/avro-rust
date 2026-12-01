# avro-rust — Avro Keyboard, next-generation engine

The Rust rewrite of Avro Keyboard: one platform-neutral engine
(`avro-core`) shared by native input shells — Windows TSF, macOS
InputMethodKit, Linux IBus/Fcitx5.

This repository is in **Phase 0/1**: the workspace and the corpus plumbing are
in place, and the Unicode halves of the modern and old fixed-layout engines are
ported. The phonetic engine and the dictionary are backed by OpenBangla's own
Rust crates rather than re-ported (`docs/DECISIONS.md` R-D17), and nothing here
is published.

## What is in this repo

| Path | What |
| --- | --- |
| `crates/avro-layout` | Layout model, key-name resolution (`keymap`), `.avrolayout` reader |
| `crates/avro-ansi` | Unicode ↔ ANSI/Bijoy: mapping tables and the stateful reorder |
| `crates/avro-phonetic` | Phonetic transliteration — `rupantor`'s Avro Phonetic grammar |
| `crates/avro-dict` | Dictionary and suggestion — `upodesh`'s FST word list |
| `crates/avro-core` | The engine: state machine, `KeyEvent` in, `Edit` out, no OS, no I/O |
| `crates/avro-ffi` | The C ABI surface (plan Appendix A) |
| `crates/avro-cli` | Corpus validator/runner and, later, the converter |
| `crates/avro-tsf`, `avro-ui` | Phase 2/3 stubs |
| `crates/avro-ibus`, `avro-fcitx5`, `avro-macos` | Phase 4 stubs |
| `tests/corpus/` | Golden key-script corpus for the fixed-layout engines (see `tests/corpus/SCHEMA.md`) |
| `tests/corpus-phonetic/` | Hand scaffolding for the unported phonetic engine, outside the runnable gate |
| `docs/DECISIONS.md` | The decisions the code cannot imply |
| `docs/PARITY.md` | The behaviour checklist the engine is judged against |

## What is NOT in this repo

- **Engine behaviour.**   `ModernEngine` / `OldEngine` implement the Unicode
  fixed-layout rules; `StubEngine` remains for shells that are not wired yet.
  The ANSI converter is still a stub; the phonetic engine and the dictionary
  delegate to OpenBangla's crates instead of being written again here.
  The behaviours are listed in `docs/PARITY.md` and land one work package at a
  time.
- **The Delphi oracle corpus.** The corpus cases shipped here are hand-derived
  from the plan (`"source": "hand"`) and run through the real fixed-layout
  engines; `corpus run` passing is therefore not parity evidence. The parity
  gate needs the corpus the Delphi harness emits (`"source": "delphi"`), so
  `corpus run --compare delphi` stays an error until those cases exist.
- **Any shell.** No TSF DLL, no IMK bundle, no IBus engine.
- **Anything from the private `Avro-Dev` repository** — no `keys/`, no
  `Secrets/`, no `AvroEncoEngine/`, no maintainer tooling.

## Build and test

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p avro-cli -- corpus validate tests/corpus
cargo run -p avro-cli -- corpus run tests/corpus
```

Windows note: the default `x86_64-pc-windows-msvc` toolchain needs the Visual
Studio C++ build tools for linking. Without them, either install the build
tools or use the self-contained GNU toolchain for local runs:

```bash
RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu cargo test --workspace
```

`rust-toolchain.toml` deliberately stays on `stable` so that CI and other
platforms resolve their own host toolchain.

## Licence

MPL-2.0 (`LICENSE`). No GPL-3.0 or unlicensed code may be copied into this
repository; `deny.toml` enforces the dependency side of that rule. Reference
projects and what each one may be used for are listed in plan §2.2.
