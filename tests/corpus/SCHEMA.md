# Corpus format (schema v1)

One case per line, JSON Lines (`*.jsonl`), one file per
**layout × style × mode**:

```text
tests/corpus/avro-phonetic.modern.unicode.jsonl
             <layout id>.<style>.<mode>.jsonl
```

A line beginning with `#` is a comment and is ignored. Comments exist so a file
can say where its expectations came from; oracle-generated files need none, and
writing one is a sign the file was edited by hand.

## A case

```json
{"id":"c000001","layout":"avro-phonetic","style":"modern","mode":"unicode","keys":["k","sh"],"expected":{"edits":[{"erase":0,"text":"ক্ষ"}],"final":"ক্ষ"},"source":"hand"}
```

| Field | Meaning |
| --- | --- |
| `id` | Unique across the whole corpus. `c` + six digits. |
| `layout` | Layout id (plan Appendix B). |
| `style` | `modern` or `old`. |
| `mode` | `unicode` or `ansi`. |
| `keys` | Logical key names, not scancodes, so the corpus is portable: `"k"`, `"sh"`, `"backspace"`. |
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

## Provenance, and why it is a field

Every case in this directory today is `"source": "hand"`: derived from the plan
and the Appendix C matrix, self-consistent (replaying the edits produces
`final`) but **not observed**. The parity gate requires
`"source": "delphi"` cases: output of the Delphi harness, which replays the
same `keys` in the Delphi engine and records what it emitted.

Replacing a hand case is not an edit of the expectation; it is regeneration of
the line by the harness. If the two disagree, the oracle wins and the
disagreement is a finding worth writing down.

## Why there are no ANSI cases yet

An ANSI expectation is a string in the legacy (Bijoy-range) encoding, which
cannot be written before the mapping tables exist (work package 1.8). Writing
one from memory would be a fabricated expectation that later passes or fails
for the wrong reason. The `mode: "ansi"` field is part of the schema and the
runner accepts it; the cases arrive with the tables.
