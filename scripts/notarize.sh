#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(awk -F'"' '/^\[workspace\.package\]/{p=1;next} /^\[/{p=0} p&&/^version *=/{print $2; exit}' "$ROOT/Cargo.toml")"
[[ -n "$VERSION" ]] || { echo "error: could not parse version from Cargo.toml" >&2; exit 1; }
APP="$ROOT/dist/SlateLink.app"
DMG="$ROOT/dist/SlateLink-${VERSION}-arm64.dmg"

: "${APPLE_SIGNING_IDENTITY:?Missing APPLE_SIGNING_IDENTITY}"
: "${APPLE_API_KEY_P8_PATH:?Missing APPLE_API_KEY_P8_PATH}"
: "${APPLE_API_KEY_ID:?Missing APPLE_API_KEY_ID}"
: "${APPLE_API_ISSUER:?Missing APPLE_API_ISSUER}"

[[ -f "$APPLE_API_KEY_P8_PATH" ]] || { echo "error: $APPLE_API_KEY_P8_PATH not found" >&2; exit 1; }
[[ -d "$APP" ]] || { echo "error: $APP not found" >&2; exit 1; }
[[ -f "$DMG" ]] || { echo "error: $DMG not found" >&2; exit 1; }

echo "[1/4] Signing nested CLI and app bundle with Developer ID + Hardened Runtime..."
codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$APP/Contents/MacOS/slatelink-cli"
codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

echo "[2/4] Rebuilding DMG with signed app bundle..."
rm -f "$DMG"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -R "$APP" "$STAGE/SlateLink.app"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "SlateLink ${VERSION}" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$DMG"

echo "[3/4] Submitting DMG for Apple notarization..."
xcrun notarytool submit "$DMG" \
  --key "$APPLE_API_KEY_P8_PATH" \
  --key-id "$APPLE_API_KEY_ID" \
  --issuer "$APPLE_API_ISSUER" \
  --wait

echo "[4/4] Stapling notarization ticket & regenerating SHA-256..."
xcrun stapler staple "$DMG"
spctl --assess --type open --context context:primary-signature -v "$DMG"
(cd "$ROOT/dist" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")
