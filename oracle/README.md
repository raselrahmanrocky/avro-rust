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

## Status: the checkout does not compile

`oracle/build.sh` fails inside the Avro checkout, before it reaches this harness:

```
Classes\clsEnglishToBangla.pas(335) Error: E2003 Undeclared identifier: 'EnableJoNukta'
Classes\clsEnglishToBangla.pas(616) Error: E2003 Undeclared identifier: 'EnableJoNukta'
Classes\clsE2BCharBased.pas(30) Fatal: F2063 Could not compile used unit 'clsEnglishToBangla.pas'
```

The unit's interface `uses` only `classes`, `sysutils`, `StrUtils`
(`clsEnglishToBangla.pas:5-8`), but it reads `EnableJoNukta` at
`clsEnglishToBangla.pas:335` and `clsEnglishToBangla.pas:616`. The identifier is
declared in `Units/uRegistrySettings.pas:87` and used nowhere else in that
unit's scope. Adding `uRegistrySettings` to that `uses` clause fixes both
errors, and that is the maintainer's call — this repository is read-only and
must not patch it.

Two smaller obstacles were already cleared and are encoded in `build.sh`:
`clsRegistry_XMLSetting.pas` includes `../ProjectDefines.inc`, which dcc32
resolves against the *project* directory (so the compiler runs with
`Keyboard and Spell checker/` as its cwd), and `jpeg`/`pngimage` need the
`Vcl.Imaging` namespaces to resolve from the precompiled units.

Until the checkout compiles, no case may be labelled `delphi`, and every row in
`docs/PARITY.md` stays `stubbed` — which is where it is now.

## Limits of what this can capture

Only unshifted keys. The modifier state is read from `GetKeyState` inside
`KeyboardFunctions.pas` (`IsLogicalShift`, `IsTrueShift`, `IsAltGr`), and a
head-less process cannot fake a real key's state. Forcing it would mean editing
those functions, and then the capture would no longer be the engine that ships.
Shifted cases (`ঁ`→`ং`, `ZWNJ`→`ZWJ`, every `Shift`-letter) therefore stay
`hand`-sourced, or need a harness that runs on a machine where the shift key can
actually be held.
