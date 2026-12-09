#!/usr/bin/env bash
# Generates the Relay launcher icons and the iOS launch image from the SVG masters in
# apps/mobile/branding/ (ADR-030, design/16 §3). macOS only: needs rsvg-convert
# (`brew install librsvg`) and sips.
#
#   scripts/gen-app-icons.sh
#
# Outputs (committed):
#   - Android legacy mipmaps (API 24-25): res/mipmap-*/ic_launcher.png, the full icon
#     clipped to a rounded square (rx = 24/108) with transparent corners.
#   - iOS AppIcon-1024.png (opaque, no alpha), AppIcon-1024-dark.png and
#     AppIcon-1024-tinted.png (with alpha).
#   - iOS LaunchImage at 288 pt (1x/2x/3x), white and dark (#FF8A65) on transparent.
# The adaptive, monochrome and splash Android icons are hand-written vector XML.
#
# Idempotent: re-running it with unchanged masters leaves no git diff.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly repo_root
readonly mobile="$repo_root/apps/mobile"
readonly branding="$mobile/branding"
readonly res="$mobile/android/app/src/main/res"
readonly appicon="$mobile/ios/Runner/Assets.xcassets/AppIcon.appiconset"
readonly launch="$mobile/ios/Runner/Assets.xcassets/LaunchImage.imageset"

for tool in rsvg-convert sips; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "gen-app-icons: $tool is required (brew install librsvg; sips ships with macOS)" >&2
    exit 1
  fi
done

for master in icon.svg icon-foreground.svg icon-ios-dark.svg icon-ios-tinted.svg; do
  if [[ ! -f "$branding/$master" ]]; then
    echo "gen-app-icons: missing master $branding/$master" >&2
    exit 1
  fi
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

render() { # render <svg> <size-px> <out.png>
  rsvg-convert --width "$2" --height "$2" --keep-aspect-ratio --format png \
    --output "$3" "$1"
}

# The full icon clipped to the legacy rounded square: the master's shapes inside a
# 108-unit clip path with rx 24.
rounded="$work/icon-rounded.svg"
{
  echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108" width="108" height="108">'
  echo '  <defs><clipPath id="legacy"><rect width="108" height="108" rx="24" ry="24"/></clipPath></defs>'
  echo '  <g clip-path="url(#legacy)">'
  sed -e '1d' -e '$d' "$branding/icon.svg"
  echo '  </g>'
  echo '</svg>'
} >"$rounded"

# 1. Android legacy mipmaps.
for entry in mdpi:48 hdpi:72 xhdpi:96 xxhdpi:144 xxxhdpi:192; do
  density="${entry%%:*}"
  size="${entry##*:}"
  mkdir -p "$res/mipmap-$density"
  render "$rounded" "$size" "$res/mipmap-$density/ic_launcher.png"
done

# 2. iOS app icons. The light icon must be opaque: a JPEG round trip drops the alpha.
mkdir -p "$appicon"
render "$branding/icon.svg" 1024 "$work/AppIcon-1024-alpha.png"
sips -s format jpeg -s formatOptions 100 "$work/AppIcon-1024-alpha.png" \
  --out "$work/AppIcon-1024.jpg" >/dev/null
sips -s format png "$work/AppIcon-1024.jpg" --out "$appicon/AppIcon-1024.png" >/dev/null
render "$branding/icon-ios-dark.svg" 1024 "$appicon/AppIcon-1024-dark.png"
render "$branding/icon-ios-tinted.svg" 1024 "$appicon/AppIcon-1024-tinted.png"

# 3. iOS launch image: the 108-unit viewport at 288 pt, like every splash surface.
mkdir -p "$launch"
for entry in "":288 "@2x":576 "@3x":864; do
  suffix="${entry%%:*}"
  size="${entry##*:}"
  render "$branding/icon-foreground.svg" "$size" "$launch/LaunchImage$suffix.png"
  render "$branding/icon-ios-dark.svg" "$size" "$launch/LaunchImageDark$suffix.png"
done

# Checklist.
missing=0
check() {
  if [[ -s "$1" ]]; then
    echo "  ok      ${1#"$repo_root"/}"
  else
    echo "  MISSING ${1#"$repo_root"/}"
    missing=1
  fi
}
echo "gen-app-icons: outputs"
for density in mdpi hdpi xhdpi xxhdpi xxxhdpi; do
  check "$res/mipmap-$density/ic_launcher.png"
done
for name in AppIcon-1024 AppIcon-1024-dark AppIcon-1024-tinted; do
  check "$appicon/$name.png"
done
for suffix in "" "@2x" "@3x"; do
  check "$launch/LaunchImage$suffix.png"
  check "$launch/LaunchImageDark$suffix.png"
done

alpha="$(sips -g hasAlpha "$appicon/AppIcon-1024.png" | awk '/hasAlpha/ {print $2}')"
if [[ "$alpha" == "no" ]]; then
  echo "  ok      AppIcon-1024.png hasAlpha: no"
else
  echo "  FAILED  AppIcon-1024.png hasAlpha: ${alpha:-unknown} (must be no)"
  missing=1
fi

if [[ "$missing" -ne 0 ]]; then
  echo "gen-app-icons: FAILED" >&2
  exit 1
fi
echo "gen-app-icons: done"
