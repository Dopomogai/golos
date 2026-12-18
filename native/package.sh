#!/bin/bash
# Produce a local preview. No network provider or signing identity is required.
set -euo pipefail
cd "$(dirname "$0")"
export MACOSX_DEPLOYMENT_TARGET=13.0
out="${1:-$PWD/../dist}"
case "$out" in /*) ;; *) echo "Use an absolute output path" >&2; exit 1;; esac
mkdir -p "$out"
app="$out/Golos.app"
dmg="$out/Golos-0.4.0-alpha.8-arm64.dmg"
for p in "$app" "$dmg" "$dmg.sha256"; do
  if [[ -e "$p" || -L "$p" ]]; then echo "Choose a new output folder. Already present: $p" >&2; exit 1; fi
done
[[ "$(uname -m)" == arm64 ]]
cargo build --release --locked
plutil -lint Info.plist
scratch=$(mktemp -d)
root="$scratch/Golos.app/Contents"
mkdir -p "$root/MacOS" "$root/Resources" "$scratch/mount"
install -m 755 target/release/golos "$root/MacOS/golos"
install -m 644 Info.plist "$root/"
for language in uk en; do
  folder="$language.lproj"
  plutil -lint "ui/$folder/InfoPlist.strings"
  mkdir -p "$root/Resources/$folder"
  install -m 644 "ui/$folder/InfoPlist.strings" "$root/Resources/$folder/"
done
node tests/icon.cjs
install -m 644 ../dist/preview/golos.icns "$root/Resources/"
"$root/MacOS/golos" --smoke
"$root/MacOS/golos" --smoke-en
node tests/screens.cjs
node tests/screens.cjs --en
cat > "$scratch/layout.py" <<'PY'
format = "UDZO"
files = [defines["app"]]
symlinks = {"Applications": "/Applications"}
background = defines["bg"]
window_rect = ((160, 150), (680, 430))
icon_size = 128
text_size = 13
show_status_bar = False
show_toolbar = False
icon_locations = {"Golos.app": (160,185), "Applications": (520,185)}
PY
"${DMGBUILD:-dmgbuild}" -s "$scratch/layout.py" -D app="$scratch/Golos.app" -D bg="$PWD/../dist/preview/background.png" "Golos" "$scratch/preview.dmg"
hdiutil verify "$scratch/preview.dmg" >/dev/null
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$scratch/mount" "$scratch/preview.dmg"
trap 'hdiutil detach "$scratch/mount"' EXIT
mounted="$scratch/mount/Golos.app/Contents"
cmp "$mounted/MacOS/golos" "$root/MacOS/golos"
[[ "$(readlink "$scratch/mount/Applications")" = /Applications ]]
[[ -f "$scratch/mount/.DS_Store" ]]
"$mounted/MacOS/golos" --smoke
hdiutil detach "$scratch/mount"
trap - EXIT
mv -n "$scratch/Golos.app" "$app"
mv -n "$scratch/preview.dmg" "$dmg"
(cd "$out"; shasum -a 256 "$(basename "$dmg")" | tee "$(basename "$dmg").sha256")
