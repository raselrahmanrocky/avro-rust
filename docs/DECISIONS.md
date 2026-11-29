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

**What it binds.** `OutputMode::Ansi` exists in the engine but is not reachable
from a shell in v1. `tests/corpus` has no ANSI cases yet: an ANSI expectation
cannot be written before the mapping tables exist (work package 1.8).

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

**What it binds.** `corpus run` exits non-zero while any case mismatches; CI
runs it with `--report-only` only until the oracle corpus exists (see the CI
comment). Phase 1 cannot be declared done without the oracle.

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
