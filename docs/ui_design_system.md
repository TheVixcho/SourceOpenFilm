# UI design system

SourceOpenFilm Studio builds every screen from one set of tokens (`studio/src/theme.rs`)
and one component kit (`studio/src/ui_kit/`). The goal is a calm, professional desktop
app: flat surfaces, one accent, consistent sizes, no ad-hoc styling.

## Rules for UI code

1. **No hard-coded colours.** Use `theme::` accessors:
   - surfaces: `BG_DARK` (canvas/viewport surround), `BG_PANEL` (panels, bars), `BG_CARD` (raised), `BG_WIDGET`, `BG_WIDGET_HOVER`, `BG_INPUT`, `HOVER_FILL`, `SELECTION_FILL`, `BORDER_SUBTLE`
   - text: `TEXT_PRIMARY`, `TEXT_MUTED`, `TEXT_FAINT`
   - meaning: `ACCENT` / `ACCENT_BLUE`, `DANGER`, `WARNING`, `SUCCESS`, `INFO`, `ON_ACCENT`, `accent_ink()`
   - canvases: `TRACK_BG`, `TRACK_BG_ALT`, `GRID_LINE`, `KEYFRAME`, `PLAYHEAD`, `OVERLAY_BG`, `OVERLAY_TEXT`, `SCRIM`
   - identity colours: `categorical(i)` (channels, tracks, nodes), `axis_color(0|1|2)` (X/Y/Z)
   - helpers: `mix(a, b, t)`, `with_alpha(c, a)`
2. **No literal font sizes, radii or fonts.** Text: `theme::title / heading / strong / muted / caption / overline / mono / error_text` (RichText builders) or `font_body / font_caption / font_compact / font_strong / font_heading / font_title`. Radii: `theme::radius::{SM, MD, LG, XL, PILL}`. Sizes: `theme::size::*`, spacing `theme::space::{XXS, XS, SM, MD, LG, XL, XXL}`.
3. **No text glyphs as icons** (`×`, `✓`, `•`, `♪`, `★`, `↺`, `"x"`, `"|<"`, `"< Key"`). Use `icons::Icon` (Material Symbols). New icons: add a 48×48 white PNG in `studio/icons/material/` (see `icons.rs`).
4. **Every user-visible string goes through i18n** (`self.i18n.t("key")`).
5. `ui_kit::guard` tests count hard-coded values per UI file; the count may only go down. Lower the file's budget in `ui_kit/guard.rs` when you clean it (target: zero).

## Components (`ui_kit`)

| Need | Use |
| --- | --- |
| Main action of a view (one per view) | `ui.add(ui_kit::Btn::primary(label).icon(Icon::X))` |
| Regular action | `Btn::secondary(label)` · toolbar/inline: `Btn::ghost(label)` · destructive: `Btn::danger` · highlighted (record/bake/key): `Btn::accent` |
| Compact (toolbars, dense rows) | `.small()` on any `Btn`; tooltips `.tooltip(..)`, shortcuts `.shortcut("Ctrl+S")`, toggles `.selected(on)` |
| Icon-only action | `ui_kit::icon_button(ui, Icon, tip)` / `icon_button_sm`, toggle: `icon_toggle(ui, Icon, on, tip)` / `icon_toggle_sm` / `icon_toggle_value` |
| Tabs / option switch | `ui_kit::tab_bar(ui, id, current, &tabs)` (fills width; when narrow the current tab keeps its label), tooltips `Tab::new(..).tip(..)`, `segmented(..)`, inline: `segmented_inline(..)`; page-level natural width: `compact_tabs` |
| Filter chips | `ui_kit::chip(ui, selected, label)` / `chip_value(ui, &mut v, value, label)` |
| On/off setting | `ui_kit::prop_toggle(ui, label, &mut bool)` or `toggle(ui, &mut bool)` (switch, not checkbox) |
| Labelled controls (inspectors) | `property_row(ui, label, |ui| ..)`, `prop_slider`, `prop_slider_suffix`, `prop_drag`, `prop_vec3`, `prop_color`, `prop_combo` |
| Group of controls | `ui_kit::Section::new(id, title).icon(..).default_open(..).show(ui, |ui| ..)` (collapsible, hairline separated) / `section_header` / `card` / `well` / `divider` |
| Lists (channels, lights, files) | `ui_kit::list_row(ui, id, selected, |ui, hovered| ..)` — show secondary actions only when `hovered` |
| Search | `ui_kit::search_field(ui, &mut text, hint)` |
| Help text | How-to text goes behind a `?`: `Section::new(..).help(text)` or `ui_kit::help_inline(ui, text)`. Short state hints: `ui_kit::hint(ui, text)`; notes/warnings: `callout(ui, Tone, Icon, text)` |
| Status | `badge(ui, text, Tone)`, `status_dot(ui, Tone)`, empty lists: `empty_state(ui, Icon, title, body)` |
| Over 3D viewports / canvases | `overlay_pill(ui, anchor, Align2, icon, text, Tone)`, `overlay_stack(..)` |
| Playback controls | `ui_kit::transport(ui, i18n, playing, TransportOpts { show_stop, show_keys })` → `TransportAction`, then `ui_kit::timecode(ui, frame, total, fps)` |
| Toolbars | `ui_kit::toolbar(ui, |ui| ..)` + `toolbar_divider(ui)` |
| Page structure | `page_header(ui, Icon, title, subtitle, |ui| actions)`, `side_panel(id, Side)` (resizable, themed), `central_frame(margin)`, `centered_column(ui, max_w, ..)` |
| Modal dialog | `ui_kit::sheet(ctx, id, title, &mut open, width, |ui| ..)` (replaces floating `egui::Window`s) |

## Layout conventions

- App shell: top app bar (menu ☰, logo → Home, page tabs, project, Export, Settings), slim status bar, console drawer.
- Pages: resizable side panel(s) via `side_panel`, central content on `BG_DARK`. Prefer side panels over fixed 50/50 `columns(2)`.
- Inspectors: sections + property rows, no cards nested in cards.
- Dense canvases (timeline, dopesheet, node graph) paint with `font_compact` and the canvas colours above; hit targets ≥ `size::CONTROL_SM`.
