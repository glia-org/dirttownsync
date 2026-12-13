# Dirt Town Sync brand

The app icon is a cloud on an asphalt tile, the classic cloud-storage shape, with its last bump dug away in two clean
benches the way an excavator leaves them: cloud storage and digging in one mark. All files here are original work for
this project, MIT like the rest of the repository, and contain nothing from Dirt Town's own art, logo or fonts.

## Files

| File | What it is |
|---|---|
| `icon.svg` | Master app icon, full colour, with gradients and highlights. Use from 40 px up. |
| `icon-16.svg` | Small master: the same mark with every edge on whole pixels and flat colours. Use at 16 to 32 px. |
| `favicon.svg` | Website favicon (the small master). |
| `icon-mono.svg` | One colour, no tile, in `currentColor`: for places that allow a single colour. |
| `wordmark.svg`, `wordmark-dark.svg` | "Dirt Town Sync" as outlines, for light and for dark backgrounds. |
| `logo-horizontal.svg`, `logo-horizontal-dark.svg` | Icon and wordmark side by side, for light and for dark backgrounds. |
| `social-preview.png` | 1280 × 640 card for the GitHub repository and link previews. |
| `OFL-Barlow.txt` | Licence of the wordmark's typeface. |

The app's own files are made from the same masters: `app/src-tauri/icons/` (`32x32.png`, `128x128.png`, `icon.png`
at 512 px, `icon.ico` with 16, 20, 24, 32, 40, 48, 64 and 256 px, `tray.png`) and the title-bar logo in
`app/ui/src/components/AppIcon.svelte`. `tray.png` is the 16-px small master at double size, so the tray at 100 %
shows exactly the small master; the one tray icon has to work on light and dark taskbars.

## Colours

| Name | Hex | Where |
|---|---|---|
| Machine yellow | `#f5b800` | the cloud |
| Lit edge | `#ffd23f` | top edge and bench treads (40 px and up) |
| Soil layers | `#9a5f00` at 28 % | lines in the cut (128 px and up) |
| Asphalt | `#26241d` | tile in the small master; `#3b372c` to `#16150f` gradient in the large one |
| Ink | `#17160f` | wordmark on light backgrounds |
| Cream | `#f4efe2` | wordmark on dark backgrounds |

Keep the icon on its tile; do not recolour, rotate or put it on a tilted banner.

## Type

The wordmark is set in **Barlow Semi Condensed** (Medium for "Dirt Town", Bold for "Sync"), upright and in mixed
case, and converted to outlines, so no font file is needed to show it. Barlow is © 2017 The Barlow Project Authors,
licensed under the SIL Open Font License 1.1 (`OFL-Barlow.txt`); it came from the `@fontsource/barlow-semi-condensed`
npm package. The social preview's lines are set in the same typeface, also as outlines.

## Icons inside the app

The app's interface icons are **Phosphor Icons** (MIT, © 2023 Phosphor Icons), taken from the
`@phosphor-icons/core` npm package at build time; only the icons the app imports end up in the bundle
(`app/ui/src/lib/icons.ts`). Bold weight in the app, Regular for the window's minimise, maximise and close glyphs,
Duotone for the site flag.

## Remaking the files

The generators live in `results/design/src/`: `marks.py` draws the cloud variants and the earlier directions on a
64-unit grid (the chosen one is `cloud-step`),
`render.sh` rasterises them with headless Edge at exact sizes, `wm.cjs` outlines the wordmark with opentype.js,
`board.py` builds `results/design/logo-board.html` and `brand.py cloud-step …` writes this folder and the app's icon
files.
