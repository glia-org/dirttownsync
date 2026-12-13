#!/bin/bash
# Regenerates the site's media from the repository:
#   - brand files from ../brand (logo, horizontal logo, favicon, social preview, touch icon)
#   - screenshots of the app's browser preview (app/ui/dist, the app's own UI against its built-in made-up data:
#     crew "Sunday Diggers", Anna, Ben, ...), 7 scenes x EN/DE, light theme: assets/img/app-<scene>-<lang>.webp
#   - the still image of the WebGL piece (assets/img/dig-still.webp), shown when WebGL is missing
# Nothing is captured from a screen. Run from anywhere (WSL on the Windows PC); needs Microsoft Edge (headless) and
# the app's UI built in ../app/ui/dist. Edge also converts PNG to WebP because no converter is installed (webp.html).
# Check first that Escape from Tarkov is not running; this starts no other program than Edge.
# The "Try it" demo copy is separate: tools/copy-demo.sh. The contour tile: tools/contours.py.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
site=$(dirname "$here")
dist="$site/../app/ui/dist"
brand="$site/../brand"
EDGE="/mnt/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"
profile='C:\Users\Paul\AppData\Local\Temp\dt-site-edge2'
tmp=/mnt/c/Users/Paul/AppData/Local/Temp/dtsite
wtmp='C:/Users/Paul/AppData/Local/Temp/dtsite'
img="$site/assets/img"

[ -f "$dist/index.html" ] || { echo "app/ui/dist not built: $dist" >&2; exit 1; }
if tasklist.exe /FI "IMAGENAME eq EscapeFromTarkov.exe" | grep -q EscapeFromTarkov; then
  echo "Escape from Tarkov is running; stopping." >&2; exit 1
fi
mkdir -p "$tmp" "$img"
conv=$(wslpath -m "$here/webp.html")

shoot() {  # shoot <url> <w> <h> <scale> <out.png> [extra edge flags]
  "$EDGE" --headless=new --disable-gpu --no-first-run --hide-scrollbars --user-data-dir="$profile" \
    --window-size=$2,$3 --force-device-scale-factor=$4 --virtual-time-budget=4000 ${6:-} \
    --screenshot="$(wslpath -w "$5")" "$1" >/dev/null 2>&1
}
webp() {  # webp <in.png> <out.webp> <quality>
  "$EDGE" --headless=new --disable-gpu --no-first-run --allow-file-access-from-files --user-data-dir="$profile" \
    --virtual-time-budget=5000 --dump-dom "file:///$conv?src=file:///$wtmp/$(basename "$1")&q=$3" 2>/dev/null \
    | grep -o 'DATA:[A-Za-z0-9+/=]\{20,\}' | tail -n1 | cut -c6- | base64 -d > "$2"
  echo "$(basename "$2") $(stat -c %s "$2") bytes"
}

# --- brand: the one place the site's logo comes from is ../brand ---
cp "$brand/icon.svg" "$img/logo.svg"
cp "$brand/logo-horizontal.svg" "$img/logo-horizontal.svg"
cp "$brand/favicon.svg" "$img/favicon.svg"
cp "$brand/social-preview.png" "$img/social-preview.png"
rm -f "$img/logo.png"
cat > "$tmp/icon.html" <<HTML
<!doctype html><body style="margin:0;background:transparent"><img src="file:///$(wslpath -m "$img/logo.svg")" width="180" height="180" style="display:block">
HTML
"$EDGE" --headless=new --disable-gpu --no-first-run --hide-scrollbars --user-data-dir="$profile" --window-size=180,180 \
  --default-background-color=00000000 --virtual-time-budget=2000 --screenshot="$(wslpath -w "$img/apple-touch-icon.png")" "file:///$wtmp/icon.html" >/dev/null 2>&1
echo "brand files copied; apple-touch-icon.png $(stat -c %s "$img/apple-touch-icon.png") bytes"

# --- screenshots of the app's browser preview ---
rm -rf "$here/preview"; cp -r "$dist" "$here/preview"
preview=$(wslpath -m "$here/preview/index.html")
for lang in en de; do
  for scene in home detail crew stale fork create-cf-paste join-ask; do
    shoot "file:///$preview?show=$scene&lang=$lang&theme=light" 1366 768 2 "$tmp/$scene-$lang.png"
    webp "$tmp/$scene-$lang.png" "$img/app-$scene-$lang.webp" 0.86
  done
done

# --- still image of the WebGL piece (the page poses it: dug ground, truck on the road) ---
shoot "file:///$(wslpath -m "$here/dig-still.html")" 980 450 2 "$tmp/dig-still.png"
webp "$tmp/dig-still.png" "$img/dig-still.webp" 0.88
rm -rf "$tmp"
