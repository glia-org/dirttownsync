#!/bin/bash
# Copies the app's built browser preview (app/ui/dist) to site/demo/, which the "Try it" section runs in a frame.
# Re-run after the app's UI changes (build it first: cd app/ui && npm run build), then re-run make-media.sh.
# Adjustments: the copy gets a robots noindex (the demo is not a page of its own) and nothing else; the app's files
# are not edited. The preview runs from plain files with its in-page mock bridge: no network, no storage outside the page.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
site=$(dirname "$here")
dist="$site/../app/ui/dist"
[ -f "$dist/index.html" ] || { echo "app/ui/dist not built: $dist" >&2; exit 1; }
rm -rf "$site/demo"; cp -r "$dist" "$site/demo"
sed -i 's|<meta charset="utf-8" />|<meta charset="utf-8" />\n    <meta name="robots" content="noindex" />|' "$site/demo/index.html"
grep -q 'name="robots"' "$site/demo/index.html" || { echo "could not add noindex" >&2; exit 1; }
echo "demo copied: $(ls "$site/demo/assets")  (app/ui/dist from $(stat -c %y "$dist/index.html" | cut -c1-16))"
