#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist/macos"
APP_BUNDLE="$DIST_DIR/RustyOBS.app"
DMG_PATH="$DIST_DIR/RustyOBS-macos.dmg"

echo "Building release binary..."
cargo build --release -p rustyobs-app --manifest-path "$ROOT_DIR/Cargo.toml"

rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources" "$APP_BUNDLE/Contents/Frameworks"

cp "$ROOT_DIR/target/release/rustyobs" "$APP_BUNDLE/Contents/MacOS/rustyobs"
cp "$ROOT_DIR/packaging/macos/Info.plist" "$APP_BUNDLE/Contents/Info.plist"
chmod +x "$APP_BUNDLE/Contents/MacOS/rustyobs"

SYPHON_FRAMEWORK="$(find "$ROOT_DIR/target/release/build" -path '*/syphon-core/*/out/frameworks/Syphon.framework' -print -quit)"
if [[ -z "$SYPHON_FRAMEWORK" ]]; then
  echo "Syphon.framework was not produced by the release build" >&2
  exit 1
fi
cp -R "$SYPHON_FRAMEWORK" "$APP_BUNDLE/Contents/Frameworks/Syphon.framework"

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "Code signing with identity: $APPLE_SIGNING_IDENTITY"
  codesign --force --options runtime --deep \
    --entitlements "$ROOT_DIR/packaging/macos/entitlements.plist" \
    --sign "$APPLE_SIGNING_IDENTITY" \
    "$APP_BUNDLE"
  codesign --verify --deep --strict "$APP_BUNDLE"
else
  echo "APPLE_SIGNING_IDENTITY not set; applying ad-hoc signature"
  codesign --force --deep --sign - "$APP_BUNDLE"
fi

echo "Creating DMG at $DMG_PATH"
rm -f "$DMG_PATH"
hdiutil create -volname "RustyOBS" -srcfolder "$APP_BUNDLE" -ov -format UDZO "$DMG_PATH"

if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
  echo "Submitting DMG for notarization..."
  xcrun notarytool submit "$DMG_PATH" --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
  xcrun stapler staple "$APP_BUNDLE"
  xcrun stapler staple "$DMG_PATH"
fi

echo "macOS bundle ready: $APP_BUNDLE and $DMG_PATH"
