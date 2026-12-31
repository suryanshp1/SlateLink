#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

echo "[1/4] Building Rust slatelink-core (release staticlib) and CLI..."
if [[ "${SLATELINK_UNIVERSAL:-0}" == "1" ]]; then
  echo "Building universal binary (arm64 + x86_64)..."
  MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release --offline --target aarch64-apple-darwin
  MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release --offline --target x86_64-apple-darwin
  mkdir -p "$ROOT/target/release"
  lipo -create -output "$ROOT/target/release/libslatelink_core.a" \
    "$ROOT/target/aarch64-apple-darwin/release/libslatelink_core.a" \
    "$ROOT/target/x86_64-apple-darwin/release/libslatelink_core.a"
  lipo -create -output "$ROOT/target/release/slatelink" \
    "$ROOT/target/aarch64-apple-darwin/release/slatelink" \
    "$ROOT/target/x86_64-apple-darwin/release/slatelink"
else
  MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release --offline
fi

echo "[2/4] Building native SwiftUI/AppKit mac-shell..."
if [[ "$ROOT/mac-shell/.build/release/SlateLinkApp" -ot "$ROOT/target/release/libslatelink_core.a" ]]; then
  rm -f "$ROOT/mac-shell/.build/release/SlateLinkApp"
fi
if [[ "${SLATELINK_UNIVERSAL:-0}" == "1" ]]; then
  swift build --package-path mac-shell -c release --arch arm64 --arch x86_64
else
  swift build --package-path mac-shell -c release
fi

echo "[3/4] Packaging dist/SlateLink.app bundle..."
ICON_ICNS="$ROOT/mac-shell/Resources/AppIcon.icns"
if [[ ! -f "$ICON_ICNS" ]]; then
  echo "Generating AppIcon.icns..."
  mkdir -p "$ROOT/mac-shell/Resources"
  TMP_ICONSET="$(mktemp -d)/AppIcon.iconset"
  swift "$ROOT/scripts/generate-icon.swift" "$TMP_ICONSET"
  iconutil -c icns "$TMP_ICONSET" -o "$ICON_ICNS"
  rm -rf "$(dirname "$TMP_ICONSET")"
fi

APP_DIR="$ROOT/dist/SlateLink.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT/mac-shell/.build/release/SlateLinkApp" "$APP_DIR/Contents/MacOS/SlateLinkApp"
cp "$ROOT/mac-shell/Info.plist" "$APP_DIR/Contents/Info.plist"
cp "$ICON_ICNS" "$APP_DIR/Contents/Resources/AppIcon.icns"
cp "$ROOT/target/release/slatelink" "$APP_DIR/Contents/MacOS/slatelink-cli"
chmod +x "$APP_DIR/Contents/MacOS/SlateLinkApp" "$APP_DIR/Contents/MacOS/slatelink-cli"

if [[ -n "${SLATELINK_DEV_ID:-}" ]]; then
  echo "[4/4] Signing SlateLink.app with Developer ID + Hardened Runtime..."
  codesign --force --options runtime --timestamp --sign "$SLATELINK_DEV_ID" "$APP_DIR/Contents/MacOS/slatelink-cli"
  codesign --force --options runtime --timestamp --sign "$SLATELINK_DEV_ID" "$APP_DIR"
else
  echo "[4/4] Ad-hoc signing SlateLink.app (nested binary first, outer bundle last)..."
  codesign --force --sign - "$APP_DIR/Contents/MacOS/slatelink-cli"
  codesign --force --sign - "$APP_DIR"
fi

echo "Built: $APP_DIR"
du -sh "$APP_DIR"
du -sh "$APP_DIR/Contents/MacOS/SlateLinkApp"
du -sh "$APP_DIR/Contents/MacOS/slatelink-cli"
