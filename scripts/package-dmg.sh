#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/dist/SlateLink.app"
VERSION="$(awk -F'"' '/^\[workspace\.package\]/{p=1;next} /^\[/{p=0} p&&/^version *=/{print $2; exit}' "$ROOT/Cargo.toml")"
if [[ -z "$VERSION" ]]; then
  echo "error: could not parse version from Cargo.toml" >&2
  exit 1
fi

ARCH="arm64"
if [[ "${SLATELINK_UNIVERSAL:-0}" == "1" ]]; then
  ARCH="universal"
fi

DMG="$ROOT/dist/SlateLink-${VERSION}-${ARCH}.dmg"

if [[ ! -d "$APP" ]]; then
  "$ROOT/scripts/build-app.sh"
fi

rm -f "$DMG" "${DMG}.sha256"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -R "$APP" "$STAGE/SlateLink.app"
ln -s /Applications "$STAGE/Applications"

hdiutil create -volname "SlateLink ${VERSION}" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
echo "Packaged DMG: $DMG"
du -sh "$DMG"

if [[ -n "${SLATELINK_DEV_ID:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$SLATELINK_DEV_ID" "$DMG"
  if [[ -n "${SLATELINK_NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$DMG" --keychain-profile "$SLATELINK_NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG"
  fi
fi

(cd "$ROOT/dist" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")
cat "${DMG}.sha256"
