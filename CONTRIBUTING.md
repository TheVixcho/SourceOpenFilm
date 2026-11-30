# Contributing to SourceOpenFilm

Thank you for helping improve **SourceOpenFilm**!

## Golden Rules

1. **Never commit Valve / Deadlock game assets** (`.vpk`, `.glb`, `.png`, `.vmdl_c`, `.blend` projects containing game models, or `vpk_mirror/`).
2. **Never modify `steamapps/common/Deadlock`** — all extraction tools must stay strictly read-only or operate on the user's cloned mirror inside `vpk_mirror/`.
3. **Never commit `config/paths.json`** — edit `config/paths.example.json` only if you add new config fields.

## Responsible Use of AI

SourceOpenFilm is a human-led project. People are responsible for its purpose, requirements, design decisions, and the behavior of every change; AI tools may assist contributors, but must not replace their judgment or accountability.

- **Core functionality must be conceived, designed, and implemented by humans.** Do not use AI-generated code for core or security-/safety-critical behavior, or submit a feature built by delegating its implementation wholesale to AI.
- AI may be used as an aid for research, navigation, documentation, translation drafts, routine tooling, test drafts, or limited assistance on non-core code. Review and understand every suggestion before using it; delegating a change wholesale to AI is not acceptable. Contributors remain responsible for correctness, licensing, privacy, and project conventions.
- Use AI to help draft or improve explanatory program comments and structural/architecture diagrams for readability. A human must verify that they are concise, technically accurate, useful, and consistent with the actual code and architecture; comments should clarify non-obvious intent rather than narrate obvious operations.
- Automated tests are welcome, including AI-assisted test drafts, but tests must be reviewed by a person and must check the intended behavior rather than merely confirm the implementation. For changes to core behavior, include manual verification by a human as well as automated checks.
- Do not submit code or test output that you cannot explain. Never provide AI services with credentials, private user data, or non-redistributable game assets.
- Disclose AI assistance in the pull request template by type of work, not by estimating AI-written lines. These self-reported categories are for transparent project-level reporting, not individual ranking or automated authorship detection. AI use alone is not grounds to judge a contributor; the same quality and review standards apply to everyone.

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
