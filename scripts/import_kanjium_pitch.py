#!/usr/bin/env python3
"""Reproducible importer for the open-licensed Kanjium pitch accent dataset (CC BY-SA 4.0).

Fetches `accents.txt` from https://github.com/mifunetoshiro/kanjium and writes a compact
gzip-compressed TSV (`word\\treading\\tdownstep`) to:
    crates/miiru-server/data/kanjium_pitch.tsv.gz
"""

import gzip
import os
import re
import sys
import urllib.request

SOURCE_URL = (
    "https://raw.githubusercontent.com/mifunetoshiro/kanjium/master/"
    "data/source_files/raw/accents.txt"
)
SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
OUT_PATH = os.path.normpath(
    os.path.join(SCRIPT_DIR, "..", "crates", "miiru-server", "data", "kanjium_pitch.tsv.gz")
)

DOWNSTEP_RE = re.compile(r"(\d+)")


def parse_primary_downstep(raw: str) -> int | None:
    for part in raw.split(","):
        m = DOWNSTEP_RE.search(part)
        if m:
            val = int(m.group(1))
            if 0 <= val <= 32:
                return val
    return None


def main() -> int:
    print(f"Fetching Kanjium accents from {SOURCE_URL} ...")
    req = urllib.request.Request(SOURCE_URL, headers={"User-Agent": "miiru-kanjium-importer/1.0"})
    with urllib.request.urlopen(req, timeout=30) as resp:
        text = resp.read().decode("utf-8")

    entries: list[tuple[str, str, int]] = []
    seen: set[tuple[str, str]] = set()

    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        cols = line.split("\t")
        if len(cols) < 3:
            continue
        word = cols[0].strip()
        reading = cols[1].strip() or word
        downstep = parse_primary_downstep(cols[2].strip())
        if not word or downstep is None:
            continue
        key = (word, reading)
        if key in seen:
            continue
        seen.add(key)
        entries.append((word, reading, downstep))

    entries.sort()
    os.makedirs(os.path.dirname(OUT_PATH), exist_ok=True)
    with gzip.open(OUT_PATH, "wt", encoding="utf-8", compresslevel=9) as gz:
        for word, reading, downstep in entries:
            gz.write(f"{word}\t{reading}\t{downstep}\n")

    size_kb = os.path.getsize(OUT_PATH) / 1024.0
    print(f"Wrote {len(entries)} entries to {OUT_PATH} ({size_kb:.1f} KiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
