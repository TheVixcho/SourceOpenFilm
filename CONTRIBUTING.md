# Contributing to SourceOpenFilm

Thank you for helping improve **SourceOpenFilm**!

## Golden Rules

1. **Never commit Valve / Deadlock game assets** (`.vpk`, `.glb`, `.png`, `.vmdl_c`, `.blend` projects containing game models, or `vpk_mirror/`).
2. **Never modify `steamapps/common/Deadlock`** — all extraction tools must stay strictly read-only or operate on the user's cloned mirror inside `vpk_mirror/`.
3. **Never commit `config/paths.json`** — edit `config/paths.example.json` only if you add new config fields.

## Adding or Updating Translations (i18n)

1. Copy `config/i18n/en.json` to `config/i18n/<lang_code>.json`.
2. Update `"_meta_name"` to the language's native display name (e.g., `"Português"`, `"Français"`).
3. Translate all string values while keeping `{placeholders}` (like `{count}`, `{anim}`, `{target}`) intact.
4. Validate key parity before opening a PR:
   ```bash
   python3 -c "import json; en=set(json.load(open('config/i18n/en.json'))); es=set(json.load(open('config/i18n/es.json'))); print(en ^ es)"
   ```

## Building from Source

```bash
cd studio
cargo build --release
```
