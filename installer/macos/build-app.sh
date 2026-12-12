#!/usr/bin/env bash
# Package macOS .app bundle from cargo release output with optional codesign and notarization.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/dist}"
APP_NAME="Photonix"
VERSION="$(grep '^version' "$REPO_ROOT/Cargo.toml" | head -1 | sed 's/.*"\(.*\)".*/\1/')"

cd "$REPO_ROOT"
echo "Building release..."
cargo build -p photonix --release

BIN="$REPO_ROOT/target/release/photonix"
if [[ ! -f "$BIN" ]]; then
  echo "Missing release binary: $BIN" >&2
  exit 1
fi

BUNDLE="$OUT_DIR/$APP_NAME.app"
CONTENTS="$BUNDLE/Contents"
MACOS="$CONTENTS/MacOS"
RESOURCES="$CONTENTS/Resources"

rm -rf "$BUNDLE"
mkdir -p "$MACOS" "$RESOURCES"

cp "$BIN" "$MACOS/photonix"
chmod +x "$MACOS/photonix"
cp -R "$REPO_ROOT/themes" "$RESOURCES/themes"
mkdir -p "$RESOURCES/locales"
for dir in "$REPO_ROOT/locales"/*/; do
  name="$(basename "$dir")"
  [[ "$name" == "_patches" ]] && continue
  mkdir -p "$RESOURCES/locales/$name"
  cp "$dir/messages.json" "$RESOURCES/locales/$name/"
done
mkdir -p "$RESOURCES/data"

cat >"$CONTENTS/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>photonix</string>
  <key>CFBundleIdentifier</key><string>dev.photonix.app</string>
  <key>CFBundleName</key><string>$APP_NAME</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeExtensions</key>
      <array><string>md</string><string>txt</string><string>json</string></array>
      <key>CFBundleTypeName</key><string>Text Document</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
    </dict>
  </array>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>Photonix Login</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>photonix</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
EOF

cat >"$MACOS/photonix-portable" <<'EOF'
#!/usr/bin/env bash
DIR="$(cd "$(dirname "$0")" && pwd)"
export PHOTONIX_PORTABLE=1
exec "$DIR/photonix" "$@"
EOF
chmod +x "$MACOS/photonix-portable"

# Code signing with hardened runtime
ENTITLEMENTS="$REPO_ROOT/installer/macos/entitlements.plist"
SIGNING_IDENTITY="${APPLE_SIGNING_IDENTITY:-${MACOS_CERTIFICATE_NAME:-}}"

if [[ -n "$SIGNING_IDENTITY" ]]; then
  echo "Codesigning $BUNDLE with identity '$SIGNING_IDENTITY'..."
  codesign --force --options runtime --deep --timestamp \
    --entitlements "$ENTITLEMENTS" \
    --sign "$SIGNING_IDENTITY" \
    "$BUNDLE"
  echo "Verifying codesign..."
  codesign --verify --deep --strict --verbose=2 "$BUNDLE"
else
  if [[ "${MACOS_REQUIRE_SIGNING:-0}" == "1" ]]; then
    echo "Error: MACOS_REQUIRE_SIGNING is set, but no signing identity provided." >&2
    exit 1
  fi
  echo "Notice: APPLE_SIGNING_IDENTITY not set. App bundle will remain unsigned/ad-hoc."
fi

ARCH="$(uname -m)"
case "$ARCH" in
  arm64) MANIFEST_ARCH="aarch64" ;;
  *) MANIFEST_ARCH="$ARCH" ;;
esac

DMG=""
if command -v hdiutil >/dev/null 2>&1; then
  DMG="$OUT_DIR/${APP_NAME}-macos-${VERSION}.dmg"
  rm -f "$DMG"
  hdiutil create -volname "$APP_NAME" -srcfolder "$BUNDLE" -ov -format UDZO "$DMG"
  echo "Created $DMG"

  if [[ -n "$SIGNING_IDENTITY" ]]; then
    echo "Codesigning DMG..."
    codesign --force --timestamp --sign "$SIGNING_IDENTITY" "$DMG"
  fi
fi

# Apple Notarization
APPLE_ID="${APPLE_ID:-}"
APPLE_APP_SPECIFIC_PASSWORD="${APPLE_APP_SPECIFIC_PASSWORD:-}"
APPLE_TEAM_ID="${APPLE_TEAM_ID:-}"

if [[ -n "$APPLE_ID" && -n "$APPLE_APP_SPECIFIC_PASSWORD" && -n "$APPLE_TEAM_ID" ]]; then
  NOTARY_TARGET="${DMG:-}"
  if [[ -z "$NOTARY_TARGET" ]]; then
    NOTARY_ZIP="$OUT_DIR/${APP_NAME}-notarize.zip"
    ditto -c -k --keepParent "$BUNDLE" "$NOTARY_ZIP"
    NOTARY_TARGET="$NOTARY_ZIP"
  fi
  echo "Submitting $NOTARY_TARGET to Apple Notary Service..."
  xcrun notarytool submit "$NOTARY_TARGET" \
    --apple-id "$APPLE_ID" \
    --password "$APPLE_APP_SPECIFIC_PASSWORD" \
    --team-id "$APPLE_TEAM_ID" \
    --wait

  if [[ -n "$DMG" ]]; then
    echo "Stapling notarization ticket to DMG..."
    xcrun stapler staple "$DMG"
  fi
  echo "Stapling notarization ticket to App Bundle..."
  xcrun stapler staple "$BUNDLE"
else
  if [[ "${MACOS_REQUIRE_NOTARIZATION:-0}" == "1" ]]; then
    echo "Error: MACOS_REQUIRE_NOTARIZATION is set, but Apple notary credentials are missing." >&2
    exit 1
  fi
  echo "Notice: Apple notary credentials not set. Skipping notarization."
fi

# Create distribution tarball with finalized bundle
ARCHIVE="$OUT_DIR/${APP_NAME}-macos-${MANIFEST_ARCH}-${VERSION}.tar.gz"
rm -f "$ARCHIVE"
tar -czf "$ARCHIVE" -C "$OUT_DIR" "${APP_NAME}.app"
echo "Created $BUNDLE"
echo "Created $ARCHIVE"
