# Dirt Town Sync website

Plain static HTML, CSS and JS, served by GitHub Pages from this folder (`.github/workflows/pages.yml` uploads `site/`
as it is on pushes to `main` that change it). Public URL: <https://glia-org.github.io/dirttownsync/>. No build step and
no third-party requests: everything is served from here; external URLs appear only as links and in the canonical and
social-preview metadata.

## Preview

Open `index.html`, or serve the folder (`python3 -m http.server 8000`, then <http://localhost:8000>). German:
`?lang=de`. Without `?lang`, the browser's language decides. The page works without JavaScript, in English only.

## Files

| Path | What it is |
| --- | --- |
| `index.html` | The page: eight numbered sections, English and German in one file (`.en` / `.de` pairs) |
| `setup/index.html` | The setup guide (copy of `docs/setup/index.html`, with its download links pointing to the releases page and its logo from `assets/img/`) |
| `demo/` | Copy of the app's built browser preview (`app/ui/dist`), run in a frame by section 02. Made by `tools/copy-demo.sh`; do not edit by hand |
| `assets/site.css` | Styles: the app's "All in" construction look drawn with CSS (kraft, steel, hazard stripes, stamps, clipboards), no font files |
| `assets/site.js` | Language switch |
| `assets/demo.js` | The "Try it" frame: loads scenes, passes language and light/dark, Reset, scaling |
| `assets/dig.js` | The WebGL piece "Dig here, it arrives there" (section 01) |
| `assets/img/logo.svg`, `logo-horizontal.svg`, `favicon.svg`, `social-preview.png`, `apple-touch-icon.png` | The logo files (see below) |
| `assets/img/app-<scene>-<lang>.webp` | Screenshots of the app's preview, made by `tools/make-media.sh` |
| `assets/img/dig-still.webp` | Still image of the WebGL piece, shown when WebGL is missing (`tools/dig-still.html`) |
| `assets/img/contours.svg` | Seamless tile of contour lines used as the page background (`tools/contours.py`) |
| `tools/make-media.sh`, `webp.html`, `dig-still.html` | Regenerate the brand copies, the screenshots and the still image |
| `tools/copy-demo.sh` | Copies `app/ui/dist` to `demo/` |
| `tools/contours.py` | Generates `contours.svg` |
| `tools/check-site.py` | Checks the site before a commit |
| `tools/preview/` | Git-ignored copy of the app's built UI that the screenshots are shot from |

## Logo

The logo comes from `brand/` in this repository and is copied by `tools/make-media.sh`, so it lives in one place:
`brand/icon.svg` becomes `assets/img/logo.svg` (setup guide), `brand/logo-horizontal.svg` the header logo,
`brand/favicon.svg` the favicon, `brand/social-preview.png` the link-preview image (`og:image`), and the
`apple-touch-icon.png` is rendered from the icon. To swap the logo, replace the files in `brand/` and run
`tools/make-media.sh`. The links are in the `<head>` of `index.html` and `setup/index.html`.

## The demo ("Try it")

`demo/` is the app's own browser preview: the real UI with its in-page mock bridge and made-up data (crew
"Sunday Diggers"). It runs from plain files, makes no requests and keeps its changes in the page. `assets/demo.js`
puts it in an `<iframe sandbox="allow-scripts allow-same-origin">` (no popups, so the links the app would open in a
browser do nothing here), sized like the app window (1160 x 760) and scaled down with CSS to fit; below 760 px of
width it uses the app's narrow layout (`&frame=narrow`, 500 px wide). The buttons on the clipboard set the preview's
`?show=` scene (names from `app/ui/src/lib/scenarios.ts`), the page's language (`&lang=`) and the Dark toggle
(`&theme=`) and reload the frame; Reset reloads the current scene. The frame loads when the section nears the
screen. Re-run `tools/copy-demo.sh` after the app's UI changes (build it first); the copy is committed because
GitHub Pages serves it. The copy made on 2026-12-13 predates the app's clipboard in the details panel.

## The WebGL piece

`assets/dig.js` is raw WebGL 2, no libraries. Two 72 x 72 height-field meshes drawn with an oblique orthographic view;
the fragment shader lights the ground and draws contour lines from its height (every fifth heavier). The left patch is
dug with the pointer or touch (round bucket, soil pushed up at the rim, a little smoothing); "Dig for me" does a
scripted trench for keyboard users. Save starts a dump truck (2D triangles, one draw for road, truck and soil) that
crosses to the right patch, tips its load, and the right patch morphs to the new heights. It draws only while
something moves or changes and not while off screen. With `prefers-reduced-motion` there is no travel: Save copies
instantly. Without WebGL 2 (or without JavaScript) the section shows `dig-still.webp` and a sentence. It is an
illustration, and its caption says so.

## Contour lines

Any contour decoration must come from a height field, never hand-drawn curves. `tools/contours.py` makes a periodic
value-noise height field, runs marching squares at evenly spaced heights (every fifth line heavier) and writes the
tile `assets/img/contours.svg`; the WebGL piece computes its lines per pixel from its own heights.

## Media

Screenshots are the app's own browser preview (`app/ui/dist`, rendered with its built-in made-up data: the crew
"Sunday Diggers", Anna, Ben and the others), never captured from a screen. After the app's UI changes:

```bash
cd app/ui && cmd.exe /c "npm run build"   # if app/ui/dist is stale
site/tools/copy-demo.sh                   # the demo copy
site/tools/make-media.sh                  # brand copies, 7 scenes x EN/DE, light theme, 1366x768 at 2x, WebP, dig-still
python3 -I site/tools/check-site.py
```

The script needs Microsoft Edge (headless) on the Windows PC and refuses to run while Escape from Tarkov runs. Screenshots are shot with Edge's `--hide-scrollbars`, so no scrollbar shows in them. Edge
also converts the PNGs to WebP, because no converter is installed. Scenes are the `?show=` names of the preview
(`home`, `detail`, `crew`, `stale`, `fork`, `create-cf-paste`, `join-ask`). The images are shown at half their pixel
size (`width="1366" height="768"`). After a re-shoot, check by hand that the alt texts in `index.html` still describe
the images (they name the stamps, buttons and people the images show).

## Checking

`python3 -I site/tools/check-site.py` parses the HTML, checks every local reference and `#fragment`, rejects `http://`
and external resources, rejects network calls in the site's scripts and in the demo bundle, and lists the external links
(and the URLs inside the demo bundle). Run it before every commit.
