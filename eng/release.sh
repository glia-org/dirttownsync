#!/usr/bin/env bash
# Builds the signed Windows installer for a release and prepares everything that goes with it.
#
#   eng/release.sh <version> [--notes "text"] [--dry-run]
#
# Run from WSL, in the repository. Needs the update signing key (see docs/releasing.md). It builds, signs,
# checks the result and PRINTS the commands that publish it. It never publishes, commits or pushes.
#
# --dry-run is for testing the script itself: it skips the clean-tree and pushed checks, takes the key from
# DTS_KEY_FILE (a throwaway key; the public key to check against in DTS_VERIFY_PUBKEY) and writes
# latest.json next to the installer instead of into updates/.
#
# Environment (all optional):
#   DTS_KEY_FILE       Windows path of the private key        (default %USERPROFILE%\.tauri\dirttown-sync.key)
#   DTS_TARGET         Windows path of the cargo target folder (default <repo>\target-release)
#   DTS_VERIFY_PUBKEY  public key content to check the signature against (dry run only)
#   DTS_SENTRY_DSN     where reports go (default: the content of the untracked eng/sentry.dsn); required for a
#                      release, never printed
set -euo pipefail

REPO_SLUG="glia-org/dirttownsync"
WIN_HOME_WIN="$(cmd.exe /c "echo %USERPROFILE%" 2>/dev/null | tr -d '\r')"
WIN_HOME="$(wslpath -u "$WIN_HOME_WIN")"
CARGO="$WIN_HOME/.cargo/bin/cargo.exe"

die() { echo "release.sh: $*" >&2; exit 1; }

# ---------------------------------------------------------------------------------------------- arguments
VERSION=""; NOTES=""; DRY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY=1 ;;
    --notes) shift; NOTES="${1:-}" ;;
    -*) die "unknown option $1" ;;
    *) [ -z "$VERSION" ] || die "one version only"; VERSION="$1" ;;
  esac
  shift
done
[ -n "$VERSION" ] || die "usage: eng/release.sh <version> [--notes \"text\"] [--dry-run]"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "'$VERSION' is not a version like 0.2.0"
[ -n "$NOTES" ] || NOTES="Dirt Town Sync $VERSION"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
case "$ROOT" in /mnt/c/*) ;; *) die "run this from the checkout on the Windows drive (/mnt/c/...)" ;; esac
WROOT="$(wslpath -w "$ROOT")"

KEY_WIN="${DTS_KEY_FILE:-$WIN_HOME_WIN\\.tauri\\dirttown-sync.key}"
KEY_WSL="$(wslpath -u "$KEY_WIN")"
TARGET_WIN="${DTS_TARGET:-$WROOT\\target-release}"
TARGET_WSL="$(wslpath -u "$TARGET_WIN")"

# ---------------------------------------------------------------------------------------------- checks
CONF="$ROOT/app/src-tauri/tauri.conf.json"
conf_get() { python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(eval("d"+sys.argv[2]))' "$CONF" "$1"; }

[ -f "$KEY_WSL" ] || die "the signing key is missing: $KEY_WIN (see docs/releasing.md)"   # existence only; the file is never read here
CONF_PUBKEY="$(conf_get '["plugins"]["updater"]["pubkey"]')"
if [ "$DRY" = 0 ]; then
  case "$CONF_PUBKEY" in PLACEHOLDER*|"") die "tauri.conf.json still has the placeholder public key; put the content of ${KEY_WIN}.pub there" ;; esac
  [ -f "$KEY_WSL.pub" ] || die "the public key is missing: ${KEY_WIN}.pub"
  [ "$(tr -d '\r\n' < "$KEY_WSL.pub")" = "$CONF_PUBKEY" ] || die "the public key in tauri.conf.json is not the content of ${KEY_WIN}.pub; installed apps would reject the update"
  [ -z "$(git status --porcelain --untracked-files=no)" ] || die "the working tree has uncommitted changes to tracked files"
  [ "$(git rev-parse HEAD)" = "$(git rev-parse '@{u}' 2>/dev/null || echo none)" ] || die "HEAD is not pushed to origin; push it first so the release tag points at what you built"
  ! git rev-parse -q --verify "refs/tags/v$VERSION" >/dev/null || die "tag v$VERSION exists already"
fi

# Where reports go (docs/design.md, "Reports"): the Sentry DSN, compiled into the app. Checked, never printed.
DSN_FILE="$ROOT/eng/sentry.dsn"
if [ -z "${DTS_SENTRY_DSN:-}" ] && [ -f "$DSN_FILE" ]; then DTS_SENTRY_DSN="$(tr -d '\r\n' < "$DSN_FILE")"; fi
if [ -n "${DTS_SENTRY_DSN:-}" ]; then
  case "$DTS_SENTRY_DSN" in https://*@*.sentry.io/*) ;; *) die "the Sentry DSN (DTS_SENTRY_DSN or eng/sentry.dsn) is not an https://<key>@<host>.sentry.io/<project> address" ;; esac
  # PRIVACY.md promises Sentry's EU data region, whose hosts are *.de.sentry.io
  case "$DTS_SENTRY_DSN" in *.de.sentry.io/*) ;; *) die "the Sentry DSN is not in Sentry's EU data region (*.de.sentry.io), which PRIVACY.md promises" ;; esac
elif [ "$DRY" = 0 ]; then
  die "the Sentry DSN is missing: put it in eng/sentry.dsn (untracked) or DTS_SENTRY_DSN; without it the release can't send reports"
else
  echo "release.sh: dry run without a Sentry DSN; this build can't send reports" >&2
fi

CONF_VERSION="$(conf_get '["version"]')"
CARGO_VERSION="$(python3 - <<'EOF'
import re
s = open("Cargo.toml").read()
m = re.search(r'\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', s, re.M | re.S)
print(m.group(1) if m else "")
EOF
)"
if [ "$DRY" = 0 ]; then
  [ "$CONF_VERSION" = "$VERSION" ] || die "app/src-tauri/tauri.conf.json says version $CONF_VERSION, not $VERSION"
  [ "$CARGO_VERSION" = "$VERSION" ] || die "Cargo.toml ([workspace.package]) says version $CARGO_VERSION, not $VERSION"
fi

TASKS="$(tasklist.exe /FI "IMAGENAME eq EscapeFromTarkov.exe" 2>/dev/null || true)"
case "$TASKS" in *EscapeFromTarkov.exe*) die "Escape from Tarkov is running; ask the owner before a long build" ;; esac

# ---------------------------------------------------------------------------------------------- build
echo "== UI"
( cd "$ROOT/app/ui" && cmd.exe /c "npm run build" )

echo "== installer (signed)"
export CARGO_TARGET_DIR="$TARGET_WIN"
export TAURI_SIGNING_PRIVATE_KEY="$KEY_WIN"        # a path; the Tauri CLI reads the file itself
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""       # the key has no password
# No path of this PC in the app: the user folder in source and dependency paths (panic locations) becomes ~,
# /cargo or /dts, and the PDB is named without its folder. The last matching prefix wins, so the widest comes first.
# C code built by dependencies (aws-lc-sys, under rustls) names its files in assertions: MSVC's /d1trimfile cuts the
# user folder off, in its long and its 8.3 spelling (cl.exe gets both).
US=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=${WIN_HOME_WIN}=~${US}--remap-path-prefix=${WIN_HOME_WIN}\\.cargo=/cargo${US}--remap-path-prefix=${WROOT}=/dts${US}-Clink-arg=/PDBALTPATH:%_PDB%"
WIN_HOME_SHORT="$(cmd.exe /c 'for %I in ("%USERPROFILE%") do @echo %~sI' 2>/dev/null | tr -d '\r')"
case "$WIN_HOME_WIN$WIN_HOME_SHORT" in *" "*) die "the user folder has a space; CFLAGS can't carry it (cc splits on spaces)" ;; esac
export CFLAGS="/d1trimfile:${WIN_HOME_WIN}\\ /d1trimfile:${WIN_HOME_SHORT}\\"
export WSLENV="CARGO_TARGET_DIR:TAURI_SIGNING_PRIVATE_KEY:TAURI_SIGNING_PRIVATE_KEY_PASSWORD:CARGO_ENCODED_RUSTFLAGS:CFLAGS"
if [ -n "${DTS_SENTRY_DSN:-}" ]; then export DTS_SENTRY_DSN; WSLENV="$WSLENV:DTS_SENTRY_DSN"; fi
OVERRIDE=""
if [ "$DRY" = 1 ]; then
  # a made-up version, and the throwaway public key, for a build that is only checked and thrown away
  mkdir -p "$TARGET_WSL/out"
  python3 - "$TARGET_WSL/out/dry-run.conf.json" "$VERSION" "${DTS_VERIFY_PUBKEY:-}" <<'EOF'
import json, sys
out, version, pubkey = sys.argv[1:4]
conf = {"version": version}
if pubkey:
    conf["plugins"] = {"updater": {"pubkey": pubkey}}
json.dump(conf, open(out, "w"))
EOF
  OVERRIDE="--config $(wslpath -w "$TARGET_WSL/out/dry-run.conf.json")"
fi
( cd "$ROOT/app" && cmd.exe /c "ui\\node_modules\\.bin\\tauri.cmd build --bundles nsis $OVERRIDE" )

BUNDLE="$TARGET_WSL/release/bundle/nsis"
BUILT="$BUNDLE/Dirt Town Sync_${VERSION}_x64-setup.exe"
[ -f "$BUILT" ] || die "the installer was not built: $BUILT"
[ -f "$BUILT.sig" ] || die "the installer has no signature file (createUpdaterArtifacts and the signing key must be set): $BUILT.sig"

echo "== check: no path of this PC in the app, and the report address in it"
EXE="$TARGET_WSL/release/dirttown-sync.exe"
python3 - "$EXE" "$WIN_HOME_WIN" <<'EOF' || die "the app holds a path under the user folder (see the remap flags above)"
import sys
data = open(sys.argv[1], "rb").read().lower()
home = sys.argv[2].lower()
needles = [home, home.replace("\\", "/")]
sys.exit(1 if any(n.encode() in data or n.encode("utf-16-le") in data for n in needles) else 0)
EOF
if [ -n "${DTS_SENTRY_DSN:-}" ]; then
  grep -a -q -F -- "$DTS_SENTRY_DSN" "$EXE" || die "the Sentry DSN did not reach the app"
fi

# ---------------------------------------------------------------------------------------------- artifacts
OUT="$TARGET_WSL/out/$VERSION"
rm -rf "$OUT"; mkdir -p "$OUT"
NAME="DirtTownSync_${VERSION}_x64-setup.exe"
cp "$BUILT" "$OUT/$NAME"
cp "$BUILT.sig" "$OUT/$NAME.sig"
( cd "$OUT" && sha256sum "$NAME" > SHA256SUMS )

URL="https://github.com/$REPO_SLUG/releases/download/v$VERSION/$NAME"
if [ "$DRY" = 1 ]; then FEED="$OUT/latest.json"; else mkdir -p "$ROOT/updates"; FEED="$ROOT/updates/latest.json"; fi
python3 - "$FEED" "$VERSION" "$NOTES" "$URL" "$OUT/$NAME.sig" <<'EOF'
import json, sys, datetime
feed, version, notes, url, sigfile = sys.argv[1:6]
sig = open(sigfile).read().strip()
doc = {
    "version": version,
    "notes": notes,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {"windows-x86_64": {"signature": sig, "url": url}},
}
open(feed, "w").write(json.dumps(doc, indent=2) + "\n")
EOF

# ---------------------------------------------------------------------------------------------- verify
echo "== check: the updater reads the feed, and the signature fits the app's public key"
export DTS_FEED_FILE="$(wslpath -w "$FEED")" DTS_FEED_VERSION="$VERSION" DTS_FEED_URL="$URL"
export DTS_VERIFY_FILE="$(wslpath -w "$OUT/$NAME")" DTS_VERIFY_SIG="$(wslpath -w "$OUT/$NAME.sig")"
WSLENV="$WSLENV:DTS_FEED_FILE:DTS_FEED_VERSION:DTS_FEED_URL:DTS_VERIFY_FILE:DTS_VERIFY_SIG"
if [ -n "${DTS_VERIFY_PUBKEY:-}" ]; then WSLENV="$WSLENV:DTS_VERIFY_PUBKEY"; fi
export WSLENV
( cd "$ROOT/app/src-tauri" && "$CARGO" test -p dirttown-sync --test feed -- --ignored --nocapture )

# ---------------------------------------------------------------------------------------------- what to run now
cat <<EOF

Built and checked $VERSION.
  installer   $OUT/$NAME
  checksums   $OUT/SHA256SUMS
  feed        $FEED
EOF
if [ "$DRY" = 1 ]; then echo "Dry run: nothing else to do."; exit 0; fi
cat <<EOF

To publish (in this order: the feed must only name an installer that can already be downloaded):

  gh release create v$VERSION --repo $REPO_SLUG --target "$(git rev-parse HEAD)" --prerelease \\
    --title "Dirt Town Sync $VERSION" --notes $(printf '%q' "$NOTES") \\
    "$OUT/$NAME" "$OUT/SHA256SUMS"

  git -C "$ROOT" add updates/latest.json && git -C "$ROOT" commit -m "Update feed: $VERSION" && git -C "$ROOT" push origin main
EOF
