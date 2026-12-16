# Corpus format (schema v1)

One case per line, JSON Lines (`*.jsonl`), one file per
**layout × style × mode**:

```text
tests/corpus/avro-jatiyo.modern.unicode.jsonl
             <layout id>.<style>.<mode>.jsonl
```

A line beginning with `#` is a comment and is ignored. Comments exist so a file
can say where its expectations came from; oracle-generated files need none, and
writing one is a sign the file was edited by hand.

## A case

```json
{"id":"c000201","layout":"avro-jatiyo","style":"old","mode":"unicode","keys":["j","g","k"],"expected":{"edits":[{"erase":0,"text":"ক"},{"erase":0,"text":"্"},{"erase":0,"text":"ত"}],"final":"ক্ত"},"source":"delphi"}
```

| Field | Meaning |
| --- | --- |
| `id` | Unique across the whole corpus. `c` + six digits. |
| `layout` | Layout id (plan Appendix B). |
| `style` | `modern` or `old`. |
| `mode` | `unicode` or `ansi`. |
| `keys` | Logical key names, not scancodes, so the corpus is portable: `"j"`, `"oem3"`, `"num0"`, `"backspace"`, `"space"`, and `"unmapped"` for raw virtual key 1 (the block-11 no-glyph control). |
| `expected.edits` | The **edit stream**: what the engine hands the shell, in order. |
| `expected.final` | The text the document holds after all edits are applied. |
| `source` | `hand` (written from the plan, provisional) or `delphi` (emitted by the oracle harness). Absent means `hand`. |

## Two rules that make this a contract

1. **`erase` is UTF-16 code units**, because that is what TSF ranges and Win32
   `WM_CHAR` text use (plan §3.4). The ANSI path may report a different count
   than the Unicode path, and the shell never recomputes it.
2. **The stream is pinned, not just the final string.** A different
   erase/append split is a regression even when the final text matches,
   because it changes what the host application sees — the whole point of the
   rewrite is to stop hosts seeing backspaces.

## Empty edits

There is exactly one edit per key, so a key that changes nothing is written as
`{"erase":0,"text":""}` rather than omitted. That covers a swallowed key (a
buffered old-style kar, a backspace that only cancels one) and a key the engine
passes to the host (space, an unmapped character). `final` is the document the
*engine's* edits produce; text the host types itself is not in it.

## Layout fixtures

`corpus run` loads `<layout>.layout.json` from `tests/fixtures/`, with one
alias: `avro-jatiyo` is the shipped `national-jatiya.layout.json`. A fixed
layout with no fixture is an error, not a skip.

The `avrophonetic*` id is the exception and loads nothing: it routes to
`PhoneticEngine`, which reads keys rather than a table, so a phonetic case names
no fixture and its `style` is recorded and ignored. Those cases live in
`tests/corpus-phonetic/`, are replayed by a unit test rather than by the parity
job, and are all `"source": "hand"` because the oracle has no phonetic mode;
see the README there.

## Provenance, and why it is a field

Most cases in this directory are `"source": "delphi"`: output of the Delphi
harness, which replays the same `keys` in the Delphi engine and records what it
emitted. A handful remain `"source": "hand"`, derived from the plan and the
Appendix C matrix, self-consistent (replaying the edits produces `final`) but
**not observed**. The parity gate is the `delphi` cases; see
`docs/PARITY.md`.

Replacing a hand case is not an edit of the expectation; it is regeneration of
the line by the harness. If the two disagree, the oracle wins and the
disagreement is a finding worth writing down.

## Why there are no ANSI cases yet

An ANSI expectation is a string in the legacy (Bijoy-range) encoding, which
cannot be written before the mapping tables exist (work package 1.8). Writing
one from memory would be a fabricated expectation that later passes or fails
for the wrong reason. The `mode: "ansi"` field is part of the schema and the
runner accepts it; the cases arrive with the tables.
