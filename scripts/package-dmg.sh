#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/dist/SlateLink.app"
VERSION="0.1.0"
DMG="$ROOT/dist/SlateLink-${VERSION}.dmg"

if [[ ! -d "$APP" ]]; then
  "$ROOT/scripts/build-app.sh"
fi

rm -f "$DMG"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -R "$APP" "$STAGE/SlateLink.app"
ln -s /Applications "$STAGE/Applications"

hdiutil create -volname "SlateLink ${VERSION}" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
echo "Packaged DMG: $DMG"
du -sh "$DMG"
shasum -a 256 "$DMG" > "${DMG}.sha256"

if [[ -n "${SLATELINK_DEV_ID:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$SLATELINK_DEV_ID" "$DMG"
  if [[ -n "${SLATELINK_NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$DMG" --keychain-profile "$SLATELINK_NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG"
  fi
fi
