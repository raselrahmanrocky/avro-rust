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
AvroOracle.exe <delphi-layout-file> <modern|old> <keys.tsv> <edits.tsv> [unicode|ansi] [mapping.json]
```

The workspace's own test fixtures are JSON, in the same shape the engine reads. This
harness still takes the Delphi build's own XML layout document: copy one out of a
Delphi install, or keep a capture directory outside this repository.

The optional sixth argument selects an `Ansi V1` … `Ansi V7` mapping file, the
same one `convert` takes, so a version can be captured *by typing* and not only
by conversion.

The optional fifth argument is the output mode Avro's `OutputIsBijoy` setting
chooses. `unicode` is the default; `ansi` sets the setting to `YES` so the
engines convert through `clsUnicodeToBijoy2000` and emit Bijoy-ANSI bytes with
their own, wider erase units. The two modes are not one stream re-encoded: in
`ansi` a pre-base kar is emitted at once instead of buffered, ZWNJ emits
nothing, and a punctuation commit erases one unit more (`docs/DECISIONS.md`
R-D19, captures `edits.*.11.tsv` against `edits.*.13.tsv`).

* `keys.tsv` — `id<TAB>press,press,press`, a press being a decimal virtual key
  with an optional modifier suffix: `s` for Shift held, `a` for AltGr held, in
  that order (`74`, `83s`, `69a`, `68sa`). The suffix describes the state the
  engine observes for that press, as holding the key down for it would.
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

Add `--mode ansi` when the capture was taken in ANSI; it writes `"mode": "ansi"`
and the edits are the wider, visual-order stream. Block 11 was imported that way
into `tests/corpus/avro-jatiyo.{old,modern}.ansi.jsonl`.

Block 16 repeats block 14's key scripts in ANSI for the six layouts block 11 does
not reach (`c0051xx` modern, `c0052xx` old), and block 17 is a Jatiya stream that
commits words with space and backspaces across the boundary (`c0053xx` modern,
`c0054xx` old):

### One capture per ANSI version

`keys.{modern,old}.versions.tsv` is block 11's and block 14's Jatiya key scripts
(22 each); replaying it with each file gives the per-version typing truth in
`tests/corpus-versions/vN/`, which `avro-cli corpus run … --ansi-mapping` checks
(block 17 is left out: it backspaces across a committed delimiter, and a version
table's wider erase units can walk past the start of that document):

The mapping files are private and stay outside this repository (R-D21); point
`AVRO_ASSETS` at the app's `assets` directory (the Rust tests read it from
there too) and the loop picks each file from it. Everything the loop writes —
`edits.*.versions.vN.tsv` and `tests/corpus-versions/` — is that file's output
and is private with it: both are gitignored and kept local, and the checks that
read them stand down elsewhere.

```
AVRO_ASSETS="${AVRO_ASSETS:-/c/Users/rasel/Desktop/Avro-Dev/assets}"
for v in 1 2 3 4 5 6 7; do
  for style in modern old; do
    ./oracle/bin/AvroOracle.exe "<path to your Delphi layout file>" \
      $style oracle/capture/keys.$style.versions.tsv \
      oracle/capture/edits.$style.versions.v$v.tsv ansi \
      "$(cygpath -w "$AVRO_ASSETS/V$v "*.json)"
    avro-cli oracle import oracle/capture/keys.$style.versions.tsv \
      oracle/capture/edits.$style.versions.v$v.tsv \
      --layout avro-jatiyo --style $style --mode ansi \
      --out tests/corpus-versions/v$v/avro-jatiyo.$style.ansi.jsonl
  done
done
```

```
for layout in avro-easy bijoy-layout bornona kyo-arabic munir-optima probhat; do
  for style in modern old; do
    ./oracle/bin/AvroOracle.exe "<path to your Delphi layout file>" \
      $style oracle/capture/keys.$style.16.$layout.tsv \
      oracle/capture/edits.$style.16.$layout.tsv ansi
  done
done
LAYOUT="<path to your Delphi layout file>"
./oracle/bin/AvroOracle.exe "$LAYOUT" modern oracle/capture/keys.modern.17.tsv \
    oracle/capture/edits.modern.17.tsv ansi
./oracle/bin/AvroOracle.exe "$LAYOUT" old oracle/capture/keys.old.17.tsv \
    oracle/capture/edits.old.17.tsv ansi
```

Both blocks were imported with `--mode ansi` into
`tests/corpus/<layout>.<style>.ansi.jsonl` and
`tests/corpus/avro-jatiyo.<style>.ansi.jsonl` respectively.

Block 18 is the held-modifier pass on Jatiya (`c0057xx` modern, `c0058xx` old)
and block 19 the reph and phala tails with their backspaces (`c0055xx` modern,
`c0056xx` old); both are single-layout, so the loop above only needs the one
fixture:

```
for style in modern old; do
  for block in 18 19 20; do
    ./oracle/bin/AvroOracle.exe "$LAYOUT" $style \
      oracle/capture/keys.$style.$block.tsv \
      oracle/capture/edits.$style.$block.tsv ansi
  done
done
```

Block 20 types one more key after each reph and phala backspace, so the engine's
screen baseline after those edits is captured too, not just the edit itself.

Blocks 21 to 24 are single-topic additions: block 21 is the held-modifier pass
on the six layouts block 18 did not reach (`c0061xx`/`c0062xx`), block 22 puts a
modifier inside a reph or phala tail on Jatiya (`c0063xx`/`c0064xx`), block 23
presses a pre-base kar on its own (`c0066xx`/`c0067xx`), and block 24 the
*different* kar while ink is live (`c0068xx`/`c0069xx`), which is what the
`AnsiSplice` anchor had to be ported for. Block 21 comes from block 14's six
layouts, block 22 from the Jatiya fixture, and blocks 23 and 24 from Avro Easy,
captured with `ansi` like the rest.

Blocks 25 and 26 are the held-modifier depth pass: every `<Key_X_Shift>`,
`<Key_X_AltGr>` and `<Key_X_ShiftAltGr>` glyph the seven fixtures define is
pressed after `j` (ক), and the punctuation keys that define no Shift+AltGr
glyph get that press as a no-glyph control. Block 25 is the modern style
(`c0070xx` Jatiya, `c0071xx` … `c0076xx` the other layouts), block 26 the old
(`c0080xx` …`c0086xx`); the captures append to the existing
`<layout>.<style>.ansi.jsonl` files:

```
for layout in national-jatiya avro-easy bijoy-layout bornona kyo-arabic munir-optima probhat; do
 for style in modern old; do
  block=25; [ $style = old ] && block=26
  ./oracle/bin/AvroOracle.exe "<path to your Delphi layout file>" \
   $style oracle/capture/keys.$style.$block.$layout.tsv \
   oracle/capture/edits.$style.$block.$layout.tsv ansi
  avro-cli oracle import oracle/capture/keys.$style.$block.$layout.tsv \
   oracle/capture/edits.$style.$block.$layout.tsv --layout "${layout/national-jatiya/avro-jatiyo}" \
   --style $style --mode ansi --out /tmp/depth.jsonl
  cat /tmp/depth.jsonl >> "tests/corpus/${layout/national-jatiya/avro-jatiyo}.$style.ansi.jsonl"
 done
done
```

Both forms take an optional final argument naming an ANSI mapping file, which
is loaded with `LoadAnsiMappingFromJSON` before anything runs:

```
./oracle/bin/AvroOracle.exe convert ansi texts.tsv out.tsv "<assets>/V3 (STM & Soumili).json"
```

The seven files the app ships (`assets/V1 … V7*.json`) are captured that way in
`converted.15.v1.tsv` … `converted.15.v7.tsv`, over the same 239 strings as the
built-in capture `converted.15.tsv`, so a version's truth is that version's
engine and not the built-in table's.

The importer replays each edit stream to compute `final`, maps virtual keys to
the corpus's logical key names, and labels every line `"source": "delphi"`.
Virtual key 1 has no layout name, so it is spelled `"unmapped"` rather than
rewritten; the block-11 key lists use it as their no-glyph control. A capture
that does not replay cleanly (erase past the start of the document, a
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
LAYOUT="<path to your Delphi layout file>"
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
(old) and `c0005xx` (modern) the second; `c0006xx` / `c0007xx` the third
(unshifted post-base kar and literal delimiters); and `c0008xx` / `c0009xx` the
fourth, which holds a modifier:

```
./oracle/bin/AvroOracle.exe "$LAYOUT" old    oracle/capture/keys.old.4.tsv    oracle/capture/edits.old.4.tsv
./oracle/bin/AvroOracle.exe "$LAYOUT" modern oracle/capture/keys.modern.4.tsv oracle/capture/edits.modern.4.tsv
avro-cli oracle import oracle/capture/keys.old.4.tsv oracle/capture/edits.old.4.tsv \
    --layout avro-jatiyo --style old    --out /tmp/old.4.jsonl
avro-cli oracle import oracle/capture/keys.modern.4.tsv oracle/capture/edits.modern.4.tsv \
    --layout avro-jatiyo --style modern --out /tmp/modern.4.jsonl
```

## How a modifier is held

The layout classes read modifiers through `KeyboardFunctions.pas`
(`IsLogicalShift`, `IsTrueShift`, `IsAltGr`; Caps Lock through
`IsKeyToggledOn`), which ask the OS: `GetAsyncKeyState` and `GetKeyState`. A
head-less process cannot physically hold a key, so before the first case the
harness rewrites its **own import table** entries for those two functions
(`PatchImport`) and answers them from the `s` / `a` suffix of the press it is
driving. Caps Lock is reported off.

That keeps the capture honest: the engine, the layout and the modifier
arithmetic are the shipped ones — only the OS answer is supplied, which is
exactly what pressing Shift does. Nothing outside the harness process is
touched, and no unit in the checkout is edited.

## Limits of what this can capture

Shift, AltGr and Shift+AltGr held for a press, and nothing else. There is no
key-up phase, no dead-key sequence, and no real timing; a case that depends on
the OS's own keyboard state (mouse-driven focus, IME switching) is out of reach.
The `IgnoreModifierState` hook in `KeyboardFunctions.pas` is not used: it reports
no modifier at all, which cannot express a held Shift.
