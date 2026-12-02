# Google Material Symbols Attribution

All PNG icon files in this directory (`studio/icons/material/*.png`) are rasterized
from official **Google Material Symbols (Rounded)** vector icons:

- Source: <https://fonts.google.com/icons> / <https://github.com/google/material-design-icons>
- Copyright: Google LLC
- License: **Apache License, Version 2.0** (<https://www.apache.org/licenses/LICENSE-2.0>)

These icons are free and open-source and may be used, modified, and redistributed
under the terms of the Apache License 2.0.

## How the PNGs are produced

Each `<name>.png` is `symbols/web/<name>/materialsymbolsrounded/<name>_48px.svg`
from google/material-design-icons (Rounded, opsz 48, wght 400, fill 0),
rasterized with `rsvg-convert -w 48 -h 48` and recoloured to a white alpha mask.
Add an icon by generating its PNG this way and adding one `Variant => "name"`
line to the `material_icons!` table in `studio/src/icons.rs`.
