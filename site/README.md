# SourceOpenFilm website

Static site: plain HTML, [Tailwind CSS](https://tailwindcss.com) v4 and a little JavaScript. There is no backend; any static host (GitHub Pages, Netlify, an nginx folder) can serve this directory as it is.

| Path | What it is |
| :--- | :--- |
| `index.html` | The page. Every visible text has `data-i18n="key"`; the English text is also written in the HTML. |
| `app.js` | Language switch (EN / ES / PT, saved in `localStorage`, `?lang=pt` forces one) and the download button that picks Linux or Windows. |
| `i18n/en.json`, `es.json`, `pt.json` | Translations. All three files must have the same keys. |
| `src/input.css` | Tailwind entry point, design tokens (`@theme`) and the self-hosted fonts. |
| `style.css` | Built CSS, committed so deploying needs no build step. |
| `img/` | Renders and app screenshots (WebP). |

## Edit and preview

```bash
cd site
npm install          # once: installs the Tailwind CLI
npm run watch        # rebuilds style.css while you edit
npm run serve        # http://localhost:8080 (needed: fetch() does not work from file://)
npm run build        # minified style.css before committing
```

## Add a language

1. Copy `i18n/en.json` to `i18n/<code>.json` and translate the values.
2. Add the code to `LANGS` in `app.js` and a button with `data-lang="<code>"` in `index.html`.

Fonts: Bricolage Grotesque and Instrument Sans (SIL Open Font License), self-hosted in `fonts/`.

## Deploy (Firebase Hosting)

The site is served at <https://sourceopenfilm.web.app> from the `web` branch.
`firebase.json` (repo root) publishes `site/` and leaves out `fonts/deadlock/`,
`src/`, `package.json` and this README, so Valve's fonts are never uploaded and
the live page uses Jost and Georgia.

```sh
npx firebase-tools login          # once
cd site && npm run build && cd ..  # rebuild style.css
npx firebase-tools deploy --only hosting
```
