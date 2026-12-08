#!/usr/bin/env python3
"""Add translation keys to config/i18n/<lang>.json without reformatting.

Usage: merge_keys.py <pending.json> [...]
Each pending file maps language code -> {key: text}, e.g.
  {"en": {"btn_close": "Close"}, "es": {"btn_close": "Cerrar"}}
Existing keys are updated in place; new keys are appended at the end.
"""
import json, re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

def merge(lang, keys):
    path = ROOT / "config" / "i18n" / f"{lang}.json"
    text = path.read_text(encoding="utf-8")
    data = json.loads(text)
    new = []
    for k, v in keys.items():
        if k in data:
            pat = re.compile(r'(\n\s*' + re.escape(json.dumps(k)) + r'\s*:\s*)"(?:[^"\\]|\\.)*"')
            text, n = pat.subn(lambda m: m.group(1) + json.dumps(v, ensure_ascii=False), text, count=1)
            if n == 0:
                raise SystemExit(f"{lang}: could not update {k}")
        else:
            new.append((k, v))
    if new:
        body = text.rstrip()
        assert body.endswith("}")
        body = body[:-1].rstrip()
        lines = ",\n".join(f"  {json.dumps(k)}: {json.dumps(v, ensure_ascii=False)}" for k, v in new)
        text = body + ",\n" + lines + "\n}\n"
    json.loads(text)
    path.write_text(text, encoding="utf-8")
    print(f"{lang}: {len(keys) - len(new)} updated, {len(new)} added")

for f in sys.argv[1:]:
    for lang, keys in json.loads(Path(f).read_text(encoding="utf-8")).items():
        merge(lang, keys)
