"""Add the words of Avro Phonetic's autocorrect database to the word list.

    python crates/avro-dict/scripts/build-words.py <Database.db3> [--dry-run]

The database (`Database.db3`, the one Avro stores its Bengali autocorrect
words in) holds tables named by their first roman syllable, each with a
`Words` column. The script:

1. takes every word of three or more characters in Bengali script (plus ZWNJ
   and ZWJ) that the list does not already have;
2. makes each roman search key with `avro_dict::to_phonetic` — that is the same
   call the table is stored with — through `word_list_tool keys`;
3. runs the reachability test through `word_list_tool check`: a typist writes
   the key with the `h` of `sh`, `bh`, `th`, `kh` and of `হ` back and with the
   retroflex letters in upper case. A row whose key reaches the word is kept as
   it is; a row that is a real word with a wrong key gets the spelling that
   produces the word as its key (the search may also write the inherent `o`,
   the chandrabindu, the reph `rr` and a hasanta `,,`); a row with no spelling
   at all is left out;
4. merges the rows into `crates/avro-dict/data/bangla-words.tsv` and sorts it.

Both steps run the Rust helper `crates/avro-core/examples/word_list_tool.rs`.
See `crates/avro-dict/data/bangla-words.md` for the format and the rules.
"""

import argparse
import pathlib
import re
import sqlite3
import subprocess
import sys
import tempfile

BENGALI = re.compile("[\u0980-\u09FF]")
OTHER_OK = {"\u200c", "\u200d"}  # ZWNJ and ZWJ, part of Bengali spelling
LATIN = re.compile("[A-Za-z0-9]")

REPO = pathlib.Path(__file__).resolve().parents[3]
LIST = REPO / "crates/avro-dict/data/bangla-words.tsv"


def database_words(path):
    """Every Bengali word of the database, with the loose ones counted."""
    conn = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    names = [
        name
        for (name,) in conn.execute(
            "select name from sqlite_master where type='table' and name != 'Suffix'"
        )
    ]
    kept, skipped = set(), {"short": 0, "long": 0, "script": 0}
    for name in names:
        for (word,) in conn.execute(f'select Words from "{name}"'):
            if not word:
                continue
            word = word.strip()
            if len(word) < 3:
                skipped["short"] += 1
            elif len(word) > 32:
                skipped["long"] += 1
            elif LATIN.search(word) or not all(
                BENGALI.match(ch) or ch in OTHER_OK for ch in word
            ):
                skipped["script"] += 1
            else:
                kept.add(word)
    return kept, skipped


def tool(mode, path):
    """One run of the Rust helper, as lines of its output."""
    done = subprocess.run(
        [
            "cargo",
            "run",
            "--release",
            "-q",
            "-p",
            "avro-core",
            "--example",
            "word_list_tool",
            "--",
            mode,
            str(path),
        ],
        cwd=REPO,
        capture_output=True,
        check=True,
    )
    return done.stdout.decode("utf-8").splitlines()


def read_list(path):
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.strip():
            key, word, weight = line.split("\t")
            rows.append((key, word, int(weight)))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("database", help="path to Avro's Database.db3")
    parser.add_argument(
        "--list",
        default=str(LIST),
        help=f"word list to add to (default: {LIST.relative_to(REPO)})",
    )
    parser.add_argument(
        "--dry-run", action="store_true", help="report the counts, write nothing"
    )
    args = parser.parse_args()

    target = pathlib.Path(args.list)
    rows = read_list(target)
    known_pairs = {(key, word) for key, word, _ in rows}
    known_words = {word for _, word, _ in rows}

    words, skipped = database_words(args.database)
    fresh = words - known_words
    print(f"database words kept {len(words)}, skipped {skipped}")
    print(f"words the list already has {len(words) - len(fresh)}, new {len(fresh)}")

    with tempfile.TemporaryDirectory() as room:
        room = pathlib.Path(room)
        word_file = room / "words.txt"
        word_file.write_text("\n".join(sorted(fresh)) + "\n", encoding="utf-8")

        keyed = room / "keyed.tsv"
        keyed.write_text("\n".join(tool("keys", word_file)) + "\n", encoding="utf-8")

        checked = room / "checked.tsv"
        checked.write_text("\n".join(tool("check", keyed)) + "\n", encoding="utf-8")

        kept, counted = [], {"as-is": 0, "rekeyed": 0, "failed": 0}
        for line in checked.read_text(encoding="utf-8").splitlines():
            path, key, word = line.split("\t")
            counted[path] += 1
            if path == "failed":
                continue
            # A short key would jump to the head of a one-letter prefix group.
            if len(key) < 3:
                continue
            if (key, word) in known_pairs:
                continue
            known_pairs.add((key, word))
            kept.append((key, word, 0))

    print(
        f"pass as they came {counted['as-is']}, re-keyed {counted['rekeyed']}, "
        f"no spelling {counted['failed']}"
    )
    print(f"rows added {len(kept)}, rows now {len(rows) + len(kept)}")

    if args.dry_run:
        return

    rows.extend(kept)
    rows.sort(key=lambda row: (row[0], -row[2], row[1]))
    with target.open("w", encoding="utf-8", newline="\n") as handle:
        for key, word, weight in rows:
            handle.write(f"{key}\t{word}\t{weight}\n")


if __name__ == "__main__":
    sys.exit(main())
