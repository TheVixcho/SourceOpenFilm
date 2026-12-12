#!/usr/bin/env python3
"""Download the hero portraits listed on https://deadlock.wiki/Heroes into assets/portraits/.

Each file is named after the hero's slug (data/deadlockrigs/heroes.json), e.g.
assets/portraits/holliday.png. The studio's Viewer roster shows them as textures. The images are Valve artwork: they stay local
(assets/ is git-ignored) and are never redistributed with the program.

Usage: python3 scripts/fetch_portraits.py [--force]
"""
import json
import re
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGE = "https://deadlock.wiki/Heroes"
UA = {"User-Agent": "SourceOpenFilm-portrait-fetch/1.0"}


def get(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=30) as r:
        return r.read()


def main():
    force = "--force" in sys.argv
    heroes = json.loads((ROOT / "data/deadlockrigs/heroes.json").read_text(encoding="utf-8"))
    by_wiki = {h["name"].replace(" ", "_"): h["slug"] for h in heroes if h["slug"] == re.sub(r"\W+", "_", h["name"].lower()).strip("_")}
    html = get(PAGE).decode("utf-8", "replace")
    names = sorted(set(re.findall(r'cdn\.deadlock\.wiki/([A-Za-z_%0-9.\-]+)_vertical\.png 2x', html)))
    out = ROOT / "assets/portraits"
    out.mkdir(parents=True, exist_ok=True)
    done = skipped = 0
    for raw in names:
        wiki = urllib.parse.unquote(raw)
        code = by_wiki.get(wiki)
        if not code:
            print("no hero for", wiki)
            continue
        dest = out / f"{code}.png"
        if dest.exists() and not force:
            skipped += 1
            continue
        data = get(f"https://cdn.deadlock.wiki/{raw}_vertical.png")
        if not data.startswith(b"\x89PNG"):
            print("not a PNG:", wiki)
            continue
        dest.write_bytes(data)
        done += 1
        print("saved", dest.relative_to(ROOT))
        time.sleep(0.3)
    print(f"{done} downloaded, {skipped} already there, {len(names)} on the page")


if __name__ == "__main__":
    main()
