#!/usr/bin/env bash
# Package Linux AppImage from cargo release output (requires appimagetool on PATH).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/dist}"
APP_ID="dev.photonix.Photonix"
VERSION="$(grep '^version' "$REPO_ROOT/Cargo.toml" | head -1 | sed 's/.*"\(.*\)".*/\1/')"

cd "$REPO_ROOT"
echo "Building release..."
cargo build -p photonix --release

BIN="$REPO_ROOT/target/release/photonix"
if [[ ! -f "$BIN" ]]; then
  echo "Missing release binary: $BIN" >&2
  exit 1
fi

APPDIR="$OUT_DIR/Photonix.AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/photonix"

cp "$BIN" "$APPDIR/usr/bin/photonix"
chmod +x "$APPDIR/usr/bin/photonix"
cp -R "$REPO_ROOT/themes" "$APPDIR/usr/share/photonix/themes"
mkdir -p "$APPDIR/usr/share/photonix/locales"
for dir in "$REPO_ROOT/locales"/*/; do
  name="$(basename "$dir")"
  [[ "$name" == "_patches" ]] && continue
  mkdir -p "$APPDIR/usr/share/photonix/locales/$name"
  cp "$dir/messages.json" "$APPDIR/usr/share/photonix/locales/$name/"
done
mkdir -p "$APPDIR/usr/share/photonix/data"

cat >"$APPDIR/photonix-portable.sh" <<'EOF'
#!/usr/bin/env bash
DIR="$(cd "$(dirname "$0")" && pwd)"
export PHOTONIX_PORTABLE=1
exec "$DIR/usr/bin/photonix" "$@"
EOF
chmod +x "$APPDIR/photonix-portable.sh"

cat >"$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
export PHOTONIX_PORTABLE=1
exec "$HERE/usr/bin/photonix" "$@"
EOF
chmod +x "$APPDIR/AppRun"

mkdir -p "$APPDIR/usr/share/applications"

cat >"$APPDIR/photonix.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Photonix
Exec=photonix %u
Icon=photonix
Categories=Utility;TextEditor;
MimeType=text/plain;text/markdown;x-scheme-handler/photonix;
StartupWMClass=photonix
EOF

cp "$APPDIR/photonix.desktop" "$APPDIR/usr/share/applications/photonix.desktop"

APPIMAGE="$OUT_DIR/Photonix-${VERSION}-x86_64.AppImage"
if command -v appimagetool >/dev/null 2>&1; then
  export APPIMAGE_EXTRACT_AND_RUN=1
  ARCH=x86_64 appimagetool "$APPDIR" "$APPIMAGE"
  echo "Created $APPIMAGE"
else
  echo "appimagetool not found; AppDir ready at $APPDIR"
  echo "Install from https://github.com/AppImage/AppImageKit/releases and re-run."
fi
