#!/usr/bin/env bash
# Build a .deb package for Photonix (requires cargo, dpkg-deb).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
cargo build -p photonix --release
VERSION="$(grep '^version' "$ROOT/Cargo.toml" | head -1 | sed 's/.*"\(.*\)".*/\1/')"
ARCH="$(dpkg --print-architecture)"
PKG="photonix_${VERSION}_${ARCH}"
STAGING="$ROOT/target/deb/$PKG"
rm -rf "$STAGING"
mkdir -p "$STAGING/DEBIAN" "$STAGING/usr/bin" "$STAGING/usr/lib/photonix" "$STAGING/usr/share/applications"

copy_locales() {
  local src="$ROOT/locales" dest="$STAGING/usr/lib/photonix/locales"
  mkdir -p "$dest"
  for dir in "$src"/*/; do
    local name
    name="$(basename "$dir")"
    if [ "$name" = "_patches" ]; then continue; fi
    mkdir -p "$dest/$name"
    cp "$dir/messages.json" "$dest/$name/"
  done
}
copy_locales

install -m755 "$ROOT/target/release/photonix" "$STAGING/usr/lib/photonix/photonix"
cat >"$STAGING/usr/bin/photonix" <<'EOF'
#!/bin/sh
case "${LANG%%.*}" in
  zh_CN|zh_CN.*|zh_SG) PHOTONIX_UPDATE_EXPLANATION="更新由系统包管理器负责，请使用 apt 升级 Photonix。" ;;
  zh_TW|zh_TW.*|zh_HK) PHOTONIX_UPDATE_EXPLANATION="更新由系統套件管理員負責，請使用 apt 升級 Photonix。" ;;
  ja|ja_JP*) PHOTONIX_UPDATE_EXPLANATION="更新はディストリビューションのパッケージマネージャーで管理されます。apt で Photonix をアップグレードしてください。" ;;
  ko|ko_KR*) PHOTONIX_UPDATE_EXPLANATION="업데이트는 배포판 패키지 관리자가 관리합니다. apt로 Photonix를 업그레이드하세요." ;;
  es|es_*) PHOTONIX_UPDATE_EXPLANATION="Las actualizaciones las gestiona el gestor de paquetes de su distribución. Use apt para actualizar Photonix." ;;
  fr|fr_*) PHOTONIX_UPDATE_EXPLANATION="Les mises à jour sont gérées par le gestionnaire de paquets de votre distribution. Utilisez apt pour mettre à jour Photonix." ;;
  de|de_*) PHOTONIX_UPDATE_EXPLANATION="Updates werden vom Paketmanager Ihrer Distribution verwaltet. Verwenden Sie apt, um Photonix zu aktualisieren." ;;
  pt|pt_BR|pt_PT) PHOTONIX_UPDATE_EXPLANATION="As atualizações são gerenciadas pelo gerenciador de pacotes da sua distribuição. Use apt para atualizar o Photonix." ;;
  ru|ru_RU*) PHOTONIX_UPDATE_EXPLANATION="Обновления управляются менеджером пакетов вашего дистрибутива. Используйте apt для обновления Photonix." ;;
  *) PHOTONIX_UPDATE_EXPLANATION="Updates are managed by your distribution package manager. Use apt to upgrade Photonix." ;;
esac
export PHOTONIX_UPDATE_EXPLANATION
exec /usr/lib/photonix/photonix "$@"
EOF
chmod 755 "$STAGING/usr/bin/photonix"
install -m644 "$ROOT/installer/linux/photonix.desktop" "$STAGING/usr/share/applications/photonix.desktop"
cat > "$STAGING/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v xdg-mime >/dev/null 2>&1; then
  xdg-mime default photonix.desktop x-scheme-handler/photonix || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
exit 0
EOF
chmod 755 "$STAGING/DEBIAN/postinst"
cat > "$STAGING/DEBIAN/control" <<EOF
Package: photonix
Version: $VERSION
Section: editors
Priority: optional
Architecture: $ARCH
Maintainer: Photonix Contributors
Description: AI-native lightweight text editor
Depends: libgtk-3-0, libxcb1
EOF
dpkg-deb --build "$STAGING" "$ROOT/target/deb/${PKG}.deb"
echo "Built $ROOT/target/deb/${PKG}.deb"
