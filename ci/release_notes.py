#!/usr/bin/env python3
"""Print the release notes of one version, taken from CHANGELOG.md.

    python3 ci/release_notes.py 0.2.18            # notes for "## 0.2.18 (...)"
    python3 ci/release_notes.py --check           # check every entry, print nothing

The Release workflow runs this before building, so a release without a CHANGELOG entry
stops right away. The output is the GitHub release body, which installed copies of
hubba show under Settings → What's new. Format (see the comment at the top of
CHANGELOG.md): "### Features", "### Improvements", "### Bug fixes"; each bullet is
"- **Title.** One short sentence." with optional details as indented sub-bullets (the
app shows only the title and short sentence); no task ids or PR numbers.
"""

import re
import sys
from pathlib import Path

CHANGELOG = Path(__file__).resolve().parent.parent / "CHANGELOG.md"
GROUPS = ("Features", "Improvements", "Bug fixes")
# The app shows "Title. Short sentence." per change, so keep both short.
MAX_TITLE = 50
MAX_SHORT = 100
BULLET = re.compile(r"^- \*\*(?P<title>[^*]+)\*\*(?P<short>.*)$")


def sections(text):
    """{version: body} for every "## <version> (date)" heading."""
    out = {}
    parts = re.split(r"^## +(.+?)\s*$", text, flags=re.M)
    for head, body in zip(parts[1::2], parts[2::2]):
        version = re.sub(r"\s*\(.*\)$", "", head).strip()
        out[version] = re.sub(r"<!--.*?-->", "", body, flags=re.S).strip()
    return out


def problems(version, body):
    errs = []
    if not body:
        errs.append("is empty")
    for g in re.findall(r"^### +(.+?)\s*$", body, flags=re.M):
        if g not in GROUPS:
            errs.append(f"has group '{g}' (use {', '.join(GROUPS)})")
    if re.search(r"\(T-\d+|\(#\d+|^Details:", body, flags=re.M):
        errs.append("mentions task ids or PR numbers, write for the person using hubba instead")
    for line in body.splitlines():
        if not line.strip() or line.startswith("### ") or line.startswith("  "):
            continue  # blank, group heading, or indented details (GitHub only)
        errs.extend(f"{e}: {line[:60]}" for e in bullet_problems(line))
    return [f"CHANGELOG.md: {version} {e}" for e in errs]


def bullet_problems(line):
    m = BULLET.match(line)
    if not m:
        return ["needs '- **Title.** One short sentence.' (details go in indented sub-bullets)"]
    title, short = m["title"].strip(), m["short"].strip()
    errs = []
    if not title.endswith((".", "!", "?")):
        errs.append("bold title should end with '.' inside the bold, like **Title.**")
    if len(title) > MAX_TITLE:
        errs.append(f"bold title is longer than {MAX_TITLE} characters")
    if len(short) > MAX_SHORT:
        errs.append(f"short sentence is longer than {MAX_SHORT} characters, move the rest to details")
    if re.search(r"[.!?] +[A-Z]", short):
        errs.append("keep it to one short sentence, move the rest to details")
    return errs


def main(argv):
    all_notes = sections(CHANGELOG.read_text(encoding="utf-8"))
    if argv == ["--check"]:
        errs = [e for v, b in all_notes.items() for e in problems(v, b)]
    elif len(argv) == 1:
        version = argv[0]
        if version not in all_notes:
            errs = [f"CHANGELOG.md has no '## {version} (date)' entry. Add one before releasing."]
        else:
            errs = problems(version, all_notes[version])
            if not errs:
                print(all_notes[version])
    else:
        print(__doc__, file=sys.stderr)
        return 2
    for e in errs:
        print(f"::error::{e}", file=sys.stderr)
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
