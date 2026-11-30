# Delphi oracle harness

The corpus can say a case is `"source": "hand"` — someone read the Pascal and
believed a result. It can also say `"source": "delphi"` — the real engine was
run and this is what it emitted. Only the second kind may close a row in
`docs/PARITY.md` (R-D5).

This directory is the second kind: a head-less console program that loads a
layout, drives the actual `TGenericLayoutModern` / `TGenericLayoutOld`, and
records the edit stream instead of typing it into a window.

## How it captures

Both layout classes already have the sink — `OnRawEmit` of type
`procedure(const EraseCount: Integer; const Text: string) of object`. When it is
assigned, the class calls it instead of `SendInput`, so no hook, message pump or
form is involved and nothing is typed into the foreground window.

```
AvroOracle.exe <layout.avrolayout> <modern|old> <keys.tsv> <edits.tsv>
```

* `keys.tsv` — `id<TAB>vk,vk,vk`, decimal virtual keys.
* `edits.tsv` — `id<TAB>field<TAB>field…`, one field per key press, each
  `erase|text` or empty when that press produced no edit (a buffered kar, a
  swallowed backspace).

UTF-8 in and out. Every case gets a fresh engine, so one case's composing buffer
cannot leak into the next.

## Building

```
oracle/build.sh                       # or: oracle/build.sh /path/to/Avro-Dev
DCC32=/path/to/dcc32 oracle/build.sh  # when Studio lives elsewhere
```

The checkout is only read. `.dcu` files go to `oracle/dcu`, the executable to
`oracle/bin`. Delphi 23.0 (compiler 36.0) is what this was written against.

## Turning a capture into corpus lines

```
avro-cli oracle import keys.tsv edits.tsv \
    --layout avro-jatiyo --style old \
    --out tests/corpus/avro-jatiyo.old.delphi.jsonl
```

The importer replays each edit stream to compute `final`, maps virtual keys to
the corpus's logical key names, and labels every line `"source": "delphi"`. A
capture that does not replay cleanly (erase past the start of the document, a
surrogate split in half, a different number of edits than keys) is an error: the
transcription may not repair the oracle.

## Status: it builds and runs

`oracle/build.sh` compiles the harness against the checkout (Delphi 36.0,
57874 lines) and `oracle/bin/AvroOracle.exe` captures both styles.

It used to stop at

```
Classes\clsEnglishToBangla.pas(335) Error: E2003 Undeclared identifier: 'EnableJoNukta'
```

which looked like a missing `uses`, and was not. `SpellChecker/` carries its own
smaller `uRegistrySettings.pas` (and its own `clsRegistry_XMLSetting.pas`,
`uDBase.pas`, `ufrmAbout.pas`); dcc32 takes the first match on the search path,
so the layout classes were compiling against the spell checker's unit, which has
no `EnableJoNukta`. `build.sh` therefore puts `Units/`, `Classes/` and `Forms/`
first and `SpellChecker/` last. Nothing in the checkout is patched.

Two other things the script encodes: `clsRegistry_XMLSetting.pas` includes
`../ProjectDefines.inc`, which dcc32 resolves against the *project* directory
(so the compiler runs with `Keyboard and Spell checker/` as its cwd), and
`jpeg`/`pngimage` need the `Vcl.Imaging` namespaces. The harness itself calls
`Application.Initialize` and `Init_KeyboardLayoutData` before `LoadLayout`,
because the VCL XML document needs COM and the key dictionary.

## Reproducing the Jatiya capture

```
./oracle/build.sh
LAYOUT="$(cygpath -w "$PWD/tests/fixtures/national-jatiya.avrolayout")"
./oracle/bin/AvroOracle.exe "$LAYOUT" old    oracle/capture/keys.old.tsv    oracle/capture/edits.old.tsv
./oracle/bin/AvroOracle.exe "$LAYOUT" modern oracle/capture/keys.modern.tsv oracle/capture/edits.modern.tsv
avro-cli oracle import oracle/capture/keys.old.tsv oracle/capture/edits.old.tsv \
    --layout avro-jatiyo --style old --out tests/corpus/avro-jatiyo.old.unicode.jsonl
avro-cli oracle import oracle/capture/keys.modern.tsv oracle/capture/edits.modern.tsv \
    --layout avro-jatiyo --style modern --out tests/corpus/avro-jatiyo.modern.unicode.jsonl
```

`oracle/capture/keys.*.tsv` is the key script (decimal virtual keys); the
`edits.*.tsv` beside it is what the Delphi engine answered. The corpus cases
`c0002xx` (old) and `c0003xx` (modern) are the first capture block; `c0004xx`
(old) and `c0005xx` (modern) are the second, added in this step.

## Limits of what this can capture

Only unshifted keys. The modifier state is read from `GetKeyState` inside
`KeyboardFunctions.pas` (`IsLogicalShift`, `IsTrueShift`, `IsAltGr`), and a
head-less process cannot fake a real key's state. Forcing it would mean editing
those functions, and then the capture would no longer be the engine that ships.
Shifted cases (`ঁ`→`ং`, `ZWNJ`→`ZWJ`, every `Shift`-letter) therefore stay
`hand`-sourced, or need a harness that runs on a machine where the shift key can
actually be held.
