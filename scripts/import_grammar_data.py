#!/usr/bin/env python3
"""
Reproducible importer for Miiru's Grammar Trainer upstream datasets.

Sources:
- Sakubi (https://sakubi.neocities.org/), CC0 1.0 Public Domain
- OpenJLPT (https://github.com/evanclan/OpenJLPT), CC BY-SA 4.0

Usage:
  python3 scripts/import_grammar_data.py \
    --sakubi /tmp/sakubi.html \
    --openjlpt /tmp/openjlpt-upstream \
    --out crates/miiru-server/data
"""

from __future__ import annotations

import argparse
import html as html_lib
import json
import re
import subprocess
import sys
from html.parser import HTMLParser
from pathlib import Path


def git_rev(repo: Path) -> str:
    try:
        out = subprocess.check_output(
            ["git", "-C", str(repo), "rev-parse", "--short", "HEAD"],
            stderr=subprocess.DEVNULL,
            text=True,
        )
        return out.strip()
    except Exception:
        return "unknown"


class SakubiHtmlToMarkdown(HTMLParser):
    """Converts Sakubi HTML fragments into clean CommonMark."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.parts: list[str] = []
        self.in_example = False
        self.example_buf: list[str] = []
        self.in_iframe = False
        self.in_ol = False
        self.ol_index = 0
        self.in_li = False
        self.li_buf: list[str] = []
        self.in_table = False
        self.table_rows: list[list[str]] = []
        self.current_row: list[str] = []
        self.in_cell = False
        self.cell_buf: list[str] = []
        self.link_href: str | None = None
        self.link_buf: list[str] = []
        self.bold_depth = 0
        self.italic_depth = 0

    def _flush_example_buf(self) -> None:
        raw = "".join(self.example_buf).strip("\n")
        self.example_buf = []
        if not raw.strip():
            return
        lines = raw.splitlines()
        quoted = []
        for line in lines:
            s = line.strip()
            quoted.append(f"> {s}  " if s else ">")
        self.parts.append("\n\n" + "\n".join(quoted) + "\n\n")

    def _append(self, text: str) -> None:
        if self.in_iframe:
            return
        if self.link_href is not None:
            self.link_buf.append(text)
        elif self.in_cell:
            self.cell_buf.append(text)
        elif self.in_table:
            return
        elif self.in_example:
            self.example_buf.append(text)
        elif self.in_li:
            self.li_buf.append(text)
        else:
            self.parts.append(text)

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        tag = tag.lower()
        attr_map = {k.lower(): (v or "") for k, v in attrs}
        if tag == "iframe":
            self.in_iframe = True
            return
        if self.in_iframe:
            return

        if tag == "div" and "example" in attr_map.get("class", "").split():
            self.in_example = True
            self.example_buf = []
        elif tag == "p":
            self._append("\n\n")
        elif tag == "br":
            if self.in_cell:
                self.cell_buf.append(" ")
            elif self.in_example:
                self.example_buf.append("\n")
            else:
                self._append("  \n")
        elif tag in ("b", "strong"):
            if self.bold_depth == 0:
                self._append("**")
            self.bold_depth += 1
        elif tag in ("i", "em", "u"):
            if self.italic_depth == 0:
                self._append("*")
            self.italic_depth += 1
        elif tag == "hr":
            self._append("\n\n---\n\n")
        elif tag == "a":
            self.link_href = attr_map.get("href", "").strip()
            self.link_buf = []
        elif tag in ("ol", "ul"):
            self.in_ol = tag == "ol"
            self.ol_index = 0
            self._append("\n\n")
        elif tag == "li":
            self.in_li = True
            self.li_buf = []
            self.ol_index += 1
        elif tag == "table":
            if self.in_example:
                self._flush_example_buf()
            self.in_table = True
            self.table_rows = []
            self.current_row = []
            self.in_cell = False
            self.cell_buf = []
        elif tag == "tr" and self.in_table:
            self.current_row = []
        elif tag in ("td", "th") and self.in_table:
            self.in_cell = True
            self.cell_buf = []

    def handle_endtag(self, tag: str) -> None:
        tag = tag.lower()
        if tag == "iframe":
            self.in_iframe = False
            return
        if self.in_iframe:
            return

        if tag == "div" and self.in_example:
            self._flush_example_buf()
            self.in_example = False
        elif tag == "p":
            self._append("\n\n")
        elif tag in ("b", "strong"):
            if self.bold_depth > 0:
                self.bold_depth -= 1
                if self.bold_depth == 0:
                    self._append("**")
        elif tag in ("i", "em", "u"):
            if self.italic_depth > 0:
                self.italic_depth -= 1
                if self.italic_depth == 0:
                    self._append("*")
        elif tag == "a" and self.link_href is not None:
            label = "".join(self.link_buf).strip()
            href = self.link_href
            self.link_href = None
            self.link_buf = []
            if label and href.startswith(("http://", "https://")):
                self._append(f"[{label}]({href})")
            else:
                self._append(label)
        elif tag == "li" and self.in_li:
            text = " ".join("".join(self.li_buf).split())
            self.in_li = False
            self.li_buf = []
            if text:
                prefix = f"{self.ol_index}. " if self.in_ol else "- "
                self.parts.append(f"{prefix}{text}\n")
        elif tag in ("ol", "ul"):
            self.in_ol = False
            self.parts.append("\n")
        elif tag in ("td", "th") and self.in_cell:
            cell = " ".join("".join(self.cell_buf).split()).replace("|", "\\|")
            self.in_cell = False
            self.cell_buf = []
            self.current_row.append(cell)
        elif tag == "tr" and self.in_table:
            if any(c.strip() for c in self.current_row):
                self.table_rows.append(self.current_row)
            self.current_row = []
        elif tag == "table" and self.in_table:
            self.in_table = False
            if self.table_rows:
                cols = max(len(r) for r in self.table_rows)
                norm = [r + [""] * (cols - len(r)) for r in self.table_rows]
                md_lines = [
                    "| " + " | ".join(norm[0]) + " |",
                    "| " + " | ".join(["---"] * cols) + " |",
                ]
                for row in norm[1:]:
                    md_lines.append("| " + " | ".join(row) + " |")
                self.parts.append("\n\n" + "\n".join(md_lines) + "\n\n")
            self.table_rows = []

    def handle_data(self, data: str) -> None:
        if self.in_iframe:
            return
        if self.italic_depth > 0 or self.bold_depth > 0:
            data = data.replace("*", "\\*")
        if self.link_href is not None:
            cleaned = re.sub(r"[ \t]*\r?\n[ \t]*", " ", data)
            self.link_buf.append(cleaned)
        elif self.in_cell:
            cleaned = re.sub(r"[ \t]*\r?\n[ \t]*", " ", data)
            self.cell_buf.append(cleaned)
        elif self.in_table:
            return
        elif self.in_example:
            cleaned = data.replace("\r", "").replace("\n", "")
            self.example_buf.append(cleaned)
        else:
            cleaned = re.sub(r"[ \t]*\r?\n[ \t]*", " ", data)
            self._append(cleaned)

    def render(self) -> str:
        text = "".join(self.parts)
        text = re.sub(r"[ \t]+\n", "\n", text)
        text = re.sub(r"\n{3,}", "\n\n", text)
        # Clean empty bold/italic pairs
        text = text.replace("****", "").replace("** **", " ")
        return text.strip()


def html_fragment_to_markdown(fragment: str) -> str:
    parser = SakubiHtmlToMarkdown()
    parser.feed(fragment)
    parser.close()
    return parser.render()


def normalize_pattern_surface(pat: str) -> list[str]:
    cleaned = pat.strip()
    variants: list[str] = []
    for part in re.split(r"[/／・、,;；]", cleaned):
        part = part.strip()
        if not part:
            continue
        no_tilde = re.sub(r"[〜～~…\.]+", "", part).strip()
        if not no_tilde:
            continue
        without_parens = re.sub(r"[（(][^）)]*[）)]", "", no_tilde).strip()
        unwrapped = re.sub(r"[（()）]", "", no_tilde).strip()
        for candidate in (unwrapped, without_parens):
            candidate = candidate.strip()
            if candidate and candidate not in variants:
                variants.append(candidate)
    return variants


def is_japanese_char(ch: str) -> bool:
    code = ord(ch)
    return (
        0x3040 <= code <= 0x309F
        or 0x30A0 <= code <= 0x30FF
        or 0x4E00 <= code <= 0x9FFF
        or 0x3400 <= code <= 0x4DBF
        or ch == "ー"
    )


def build_match_patterns(item: dict) -> list[str]:
    candidates: list[str] = []

    def add_candidate(s: str) -> None:
        s = s.strip()
        if not s or not any(is_japanese_char(c) for c in s):
            return
        if s not in candidates:
            candidates.append(s)

    for frag in normalize_pattern_surface(item.get("pattern", "")):
        add_candidate(frag)

    reading = item.get("reading") or ""
    if reading:
        for frag in normalize_pattern_surface(reading):
            add_candidate(frag)

    multi = [c for c in candidates if len(c) >= 2]
    if multi:
        candidates = multi

    examples = item.get("examples") or []
    example_texts = [ex.get("ja", "") for ex in examples]
    verified = [c for c in candidates if any(c in ex for ex in example_texts)]
    unverified = [c for c in candidates if c not in verified]
    ordered = verified + unverified
    ordered.sort(key=lambda s: (s not in verified, -len(s), s))
    return ordered[:8]


def classify_register(tags: list[str], notes: str) -> str:
    tag_set = {t.lower() for t in tags}
    low = notes.lower()
    if tag_set & {"casual", "spoken", "colloquial", "slang", "conversational"} or any(
        k in low for k in ("colloquial", "conversational", "spoken japanese", "very casual", "casual speech")
    ):
        return "spoken"
    if tag_set & {"written", "literary", "archaic"} or any(
        k in low for k in ("written japanese", "literary", "bookish", "formal written", "written/formal")
    ):
        return "written"
    if tag_set & {"formal", "keigo", "polite", "honorific", "humble"} or any(
        k in low for k in ("formal;", "very formal", "business", "honorific", "humble", "keigo")
    ):
        return "formal"
    return "neutral"


def import_openjlpt(openjlpt_dir: Path) -> list[dict]:
    grammar_dir = openjlpt_dir / "data" / "json" / "grammar"
    levels = ["n5", "n4", "n3", "n2", "n1"]
    points: list[dict] = []

    for lvl in levels:
        path = grammar_dir / f"{lvl}.json"
        if not path.exists():
            raise FileNotFoundError(f"Missing OpenJLPT file: {path}")
        raw_items = json.loads(path.read_text(encoding="utf-8"))
        for item in raw_items:
            examples = []
            for ex in item.get("examples") or []:
                ja = (ex.get("ja") or "").strip()
                en = (ex.get("en") or "").strip()
                furigana = (ex.get("furigana") or "").strip() or None
                if ja and en:
                    examples.append({"ja": ja, "furigana": furigana, "en": en})

            tags = [t.strip() for t in (item.get("tags") or []) if t.strip()]
            notes = (item.get("notes") or "").strip()
            points.append(
                {
                    "id": item["id"].strip(),
                    "pattern": item["pattern"].strip(),
                    "reading": (item.get("reading") or "").strip() or None,
                    "romaji": (item.get("romaji") or "").strip(),
                    "level": item["level"].strip().upper(),
                    "meaning": item["meaning"].strip(),
                    "formation": (item.get("formation") or "").strip(),
                    "examples": examples,
                    "tags": tags,
                    "notes": notes,
                    "register": classify_register(tags, notes),
                    "match_patterns": build_match_patterns(item),
                    "related_ids": [],
                    "sakubi_chapter_id": None,
                }
            )

    surface_to_ids: dict[str, list[str]] = {}
    for pt in points:
        for frag in normalize_pattern_surface(pt["pattern"]):
            if len(frag) >= 2:
                surface_to_ids.setdefault(frag, []).append(pt["id"])
        if pt["reading"]:
            for frag in normalize_pattern_surface(pt["reading"]):
                if len(frag) >= 2:
                    surface_to_ids.setdefault(frag, []).append(pt["id"])

    tilde_re = re.compile(r"[〜～]([ぁ-んァ-ヶ一-龯ー]{2,12})")
    for pt in points:
        related: list[str] = []
        notes = pt.get("notes") or ""
        for m in tilde_re.finditer(notes):
            mention = m.group(1)
            matched_ids = surface_to_ids.get(mention)
            if not matched_ids:
                for length in range(len(mention) - 1, 1, -1):
                    sub = mention[:length]
                    if sub in surface_to_ids:
                        matched_ids = surface_to_ids[sub]
                        break
            if matched_ids:
                for rid in matched_ids:
                    if rid != pt["id"] and rid not in related:
                        related.append(rid)
        pt["related_ids"] = related[:8]

    # Ensure bidirectional confusable-pair links between OpenJLPT points
    by_id = {pt["id"]: pt for pt in points}
    for pt in points:
        for rid in list(pt["related_ids"]):
            other = by_id.get(rid)
            if other is not None and pt["id"] not in other["related_ids"] and len(other["related_ids"]) < 8:
                other["related_ids"].append(pt["id"])

    return points


SAKUBI_CHAPTER_GRAMMAR: dict[str, list[str]] = {
    "sakubi-being": ["desu", "da", "deshita", "de-wa-arimasen-ja-nai"],
    "sakubi-case": ["wa", "ga-subject", "o"],
    "sakubi-no": ["no"],
    "sakubi-moving": [
        "ni-time",
        "ni-destination",
        "ni-location",
        "ni-indirect-object",
        "ni-frequency",
        "e",
        "kara-from",
        "ni-iku",
    ],
    "sakubi-negation": ["nai", "ku-nai-katta-ku-nakatta"],
    "sakubi-theverbstrikesback": ["ta"],
    "sakubi-te": ["te", "te-kara", "e-ro"],
    "sakubi-dewa": ["de-place", "de-means", "kute-de"],
    "sakubi-relativity": ["na-na-adjective"],
    "sakubi-irregularity": [
        "masu",
        "masen",
        "mashita",
        "masen-deshita",
        "mashou",
        "mashou-ka",
    ],
    "sakubi-questions": [
        "ka-question",
        "ka-embedded-question",
        "ka-dou-ka",
        "n-desu-no-desu",
        "kana-kashira",
    ],
    "sakubi-more": ["mo", "mo-emphasis", "to-and", "to-with"],
    "sakubi-existing": ["ga-aru-ga-iru"],
    "sakubi-enduring": ["te-iru", "te-aru"],
    "sakubi-demonstrating": [
        "kore-sore-are-dore",
        "kono-sono-ano-dono",
        "koko-soko-asoko-doko",
    ],
    "sakubi-passive": ["reru-rareru-passive"],
    "sakubi-potential": ["eru-rareru-potential", "koto-ga-dekiru"],
    "sakubi-wanting": ["ou-you", "tai", "ga-hoshii", "te-hoshii", "tagaru", "you-to-omou"],
    "sakubi-if": ["ba", "ba-yokatta"],
    "sakubi-quoting": ["to-iu-named", "to-iu-say"],
    "sakubi-enders": ["ne", "yo", "sa"],
    "sakubi-kindly": ["nasai", "o-kudasai", "te-kudasai", "naide-kudasai", "na-prohibition"],
    "sakubi-kamokamo": ["nani-ka-dare-ka-doko-ka", "nani-mo-nai-dare-mo-nai"],
    "sakubi-nominalizing": ["no-koto-nominalizer", "tokoro-da", "koto-ga-aru", "ta-koto-ga-aru"],
    "sakubi-just": ["dake", "bakari", "ta-bakari", "shika-nai"],
    "sakubi-still": ["mou-ta", "mada-te-inai"],
    "sakubi-donotwant": ["te-mo-ii", "nakute-mo-ii", "te-mo-kamawanai", "masen-ka", "hou-ga-ii"],
    "sakubi-lists": ["ya", "toka-toka", "ka-or", "nado"],
    "sakubi-comparing": [
        "yori",
        "no-hou-ga-yori",
        "to-to-dochira-ga",
        "no-naka-de-ga-ichiban",
    ],
    "sakubi-phrasalverbs": [
        "ku-naru-ni-naru",
        "ku-suru-ni-suru",
        "ni-suru",
        "koto-ni-naru",
        "koto-ni-suru",
        "seru-saseru",
        "serareru-saserareru",
        "sasete-kudasai",
    ],
    "sakubi-bonux": ["te-miru", "to-omou"],
    "sakubi-without": ["naide"],
    "sakubi-ifandwhen": ["to", "tara", "tara-dou", "nara"],
    "sakubi-concurrence": ["nagara", "aida-aida-ni"],
    "sakubi-but": ["ga-but", "kedo-keredomo", "te-mo-de-mo"],
    "sakubi-entailment": ["kara-reason", "node", "te-reason"],
    "sakubi-linking": [
        "noni-although",
        "noni-purpose",
        "you-ni",
        "you-ni-naru",
        "you-ni-suru",
        "tame-ni",
        "shi",
    ],
    "sakubi-aspect": ["te-shimau-chau", "te-iku", "te-kuru", "te-oku"],
    "sakubi-butimeanlike": ["de-mo-suggestion"],
    "sakubi-oughta": ["hazu-da", "hazu-ga-nai", "kamo-shirenai", "deshou", "darou"],
    "sakubi-approximately": [
        "goro",
        "kurai-gurai",
        "tari-tari-suru",
        "made",
        "made-ni",
        "hodo-nai",
        "sugiru",
    ],
    "sakubi-thetime": ["mae-ni", "ato-de", "toki"],
    "sakubi-likeness": ["rashii", "sou-da-appearance", "sou-da-hearsay", "you-da", "mitai"],
    "sakubi-giving": [
        "ageru-kureru-morau",
        "te-ageru",
        "te-kureru",
        "te-morau",
        "te-kudasaru-te-itadaku",
        "te-kuremasen-ka-te-itadakemasen-ka",
    ],
    "sakubi-wrongness": [
        "te-wa-ikenai",
        "nakereba-naranai-nakute-wa-ikenai",
        "nai-to-ikenai-nakucha",
    ],
}


def import_sakubi(sakubi_html: Path, grammar_points: list[dict]) -> list[dict]:
    raw_html = sakubi_html.read_text(encoding="utf-8")
    start = raw_html.find('<h2 id="intro">')
    if start < 0:
        raise ValueError("Could not find Sakubi Introduction heading")
    end = raw_html.find("<h2>The End</h2>", start)
    if end < 0:
        end = len(raw_html)
    body = raw_html[start:end]

    # Tokenize by h2/h3/h4 headings with ids or section headers
    heading_re = re.compile(
        r"<(h[234])([^>]*)>(.*?)</\1>",
        flags=re.DOTALL | re.IGNORECASE,
    )
    matches = list(heading_re.finditer(body))

    n5_n4 = [p for p in grammar_points if p["level"] in ("N5", "N4")]
    point_by_id = {p["id"]: p for p in grammar_points}

    chapters: list[dict] = []
    current_section = "Foundation"
    current_part = "Introduction"
    seq = 0

    for idx, m in enumerate(matches):
        tag = m.group(1).lower()
        attrs = m.group(2)
        inner_title = html_lib.unescape(re.sub(r"<[^>]+>", "", m.group(3))).strip()
        inner_title = " ".join(inner_title.split())

        id_match = re.search(r'id=["\']?([a-zA-Z0-9_-]+)["\']?', attrs)
        html_id = id_match.group(1) if id_match else None

        next_start = matches[idx + 1].start() if idx + 1 < len(matches) else len(body)
        chunk_html = body[m.end() : next_start]

        if tag == "h2":
            if html_id == "intro":
                body_md = html_fragment_to_markdown(chunk_html)
                summary = extract_summary(body_md)
                chapters.append(
                    {
                        "id": "sakubi-intro",
                        "number": seq,
                        "title": "Introduction",
                        "section": "Foundation",
                        "part": "Introduction",
                        "summary": summary,
                        "body_markdown": body_md,
                        "related_grammar_ids": [],
                    }
                )
                seq += 1
            else:
                current_section = inner_title.title()
            continue

        if tag == "h3":
            current_part = inner_title
            continue

        if tag == "h4" and html_id:
            # Strip leading "Lesson N: " prefix for cleaner display title while preserving Intermission / Optional labels
            display_title = re.sub(r"^Lesson\s+\d+:\s*", "", inner_title).strip()
            body_md = html_fragment_to_markdown(chunk_html)
            summary = extract_summary(body_md)

            chapter_id = f"sakubi-{html_id}"
            curated = SAKUBI_CHAPTER_GRAMMAR.get(chapter_id)
            if curated is not None:
                related_ids = [rid for rid in curated if rid in point_by_id]
            else:
                related_ids = []
                if not display_title.startswith("Intermission"):
                    for pt in n5_n4:
                        frags = normalize_pattern_surface(pt["pattern"])
                        if any(len(f) >= 2 and f in display_title for f in frags):
                            if pt["id"] not in related_ids:
                                related_ids.append(pt["id"])

            for rid in related_ids:
                pt = point_by_id.get(rid)
                if pt is not None and pt["sakubi_chapter_id"] is None:
                    pt["sakubi_chapter_id"] = chapter_id

            chapters.append(
                {
                    "id": chapter_id,
                    "number": seq,
                    "title": display_title,
                    "section": current_section,
                    "part": current_part,
                    "summary": summary,
                    "body_markdown": body_md,
                    "related_grammar_ids": related_ids,
                }
            )
            seq += 1

    return chapters


def extract_summary(body_md: str) -> str:
    for para in body_md.split("\n\n"):
        p = para.strip()
        if not p or p.startswith(("#", ">", "-", "*", "|", "```", "1.")):
            continue
        plain = re.sub(r"[*_`]", "", p)
        plain = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", plain)
        plain = " ".join(plain.split())
        if len(plain) > 150:
            plain = plain[:147].rsplit(" ", 1)[0].rstrip(".,;:") + "…"
        return plain
    return ""


def main() -> int:
    parser = argparse.ArgumentParser(description="Import Sakubi & OpenJLPT grammar data for Miiru")
    parser.add_argument("--sakubi", type=Path, required=True, help="Path to Sakubi HTML file")
    parser.add_argument("--openjlpt", type=Path, required=True, help="Path to cloned OpenJLPT repo")
    parser.add_argument("--out", type=Path, required=True, help="Output data directory")
    args = parser.parse_args()

    args.out.mkdir(parents=True, exist_ok=True)

    grammar_points = import_openjlpt(args.openjlpt)
    chapters = import_sakubi(args.sakubi, grammar_points)

    catalog = {
        "sources": {
            "sakubi": {
                "name": "Sakubi",
                "url": "https://sakubi.neocities.org/",
                "license": "CC0 1.0",
                "license_url": "https://creativecommons.org/publicdomain/zero/1.0/",
                "revision": "neocities",
                "note": "Sakubi: Yesterday's Grammar Guide (CC0 1.0 Public Domain).",
            },
            "openjlpt": {
                "name": "OpenJLPT",
                "url": "https://github.com/evanclan/OpenJLPT",
                "license": "CC BY-SA 4.0",
                "license_url": "https://creativecommons.org/licenses/by-sa/4.0/",
                "revision": git_rev(args.openjlpt),
                "note": "Contains data from OpenJLPT (CC BY-SA 4.0), which uses JMdict and KANJIDIC2 (EDRDG), Jonathan Waller's JLPT lists, and Tatoeba.",
            },
        },
        "chapters": chapters,
        "grammar_points": grammar_points,
    }

    out_path = args.out / "grammar_catalog.json"
    out_path.write_text(
        json.dumps(catalog, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )

    by_level: dict[str, int] = {}
    linked_points = 0
    for pt in grammar_points:
        by_level[pt["level"]] = by_level.get(pt["level"], 0) + 1
        if pt["sakubi_chapter_id"]:
            linked_points += 1

    print(f"Wrote {out_path} ({out_path.stat().st_size:,} bytes)")
    print(f"  Sakubi chapters: {len(chapters)}")
    print(f"  OpenJLPT points: {len(grammar_points)} ({by_level}), linked to Sakubi: {linked_points}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
