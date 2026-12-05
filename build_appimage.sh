#!/usr/bin/env bash
# ==============================================================================
# Spleen AppImage Build Script
# Erstellt ein eigenständiges, portables AppImage für Spleen (Wayland Screen Recorder)
# ==============================================================================

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "${SCRIPT_DIR}"

APP_NAME="Spleen"
APP_ID="spleen"
VERSION=$(grep '^version = ' Cargo.toml | cut -d '"' -f 2 || echo "0.1.0")
ARCH="x86_64"
OUTPUT_APPIMAGE="${APP_NAME}-${VERSION}-${ARCH}.AppImage"
BUILD_DIR="${SCRIPT_DIR}/target/appimage_build"
APP_DIR="${BUILD_DIR}/AppDir"
CACHE_DIR="${SCRIPT_DIR}/target/tools"

echo "=== 🔨 Baue ${APP_NAME} v${VERSION} (${ARCH}) AppImage ==="

# 1. Cargo Release Build
echo "--> 1. Kompiliere Release-Binary..."
export PATH="${HOME}/.cargo/bin:${PATH}"
cargo build --release

BINARY_PATH="${SCRIPT_DIR}/target/release/${APP_ID}"
if [ ! -f "${BINARY_PATH}" ]; then
    echo "❌ Fehler: Binary ${BINARY_PATH} wurde nicht gefunden!" >&2
    exit 1
fi

# 2. Bereite AppDir Struktur vor
echo "--> 2. Erstelle AppDir-Struktur..."
rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/usr/bin"
mkdir -p "${APP_DIR}/usr/share/applications"
mkdir -p "${APP_DIR}/usr/share/icons/hicolor/256x256/apps"

# Binary kopieren
cp "${BINARY_PATH}" "${APP_DIR}/usr/bin/${APP_ID}"
chmod +x "${APP_DIR}/usr/bin/${APP_ID}"

# Icon kopieren
if [ -f "${SCRIPT_DIR}/spleenicon.png" ]; then
    cp "${SCRIPT_DIR}/spleenicon.png" "${APP_DIR}/${APP_ID}.png"
    cp "${SCRIPT_DIR}/spleenicon.png" "${APP_DIR}/usr/share/icons/hicolor/256x256/apps/${APP_ID}.png"
    ln -sf "${APP_ID}.png" "${APP_DIR}/.DirIcon"
fi

# Desktop-Datei erstellen
cat <<EOF > "${APP_DIR}/${APP_ID}.desktop"
[Desktop Entry]
Name=Spleen
Comment=Schlanker Wayland Screen Recorder in Rust
Exec=spleen %U
Icon=${APP_ID}
Terminal=false
Type=Application
Categories=AudioVideo;Recorder;
StartupNotify=true
StartupWMClass=spleen
EOF
cp "${APP_DIR}/${APP_ID}.desktop" "${APP_DIR}/usr/share/applications/${APP_ID}.desktop"

# AppRun Skript erstellen
cat <<'EOF' > "${APP_DIR}/AppRun"
#!/bin/sh
SELF=$(readlink -f "$0")
HERE=${SELF%/*}
export PATH="${HERE}/usr/bin:${PATH}"
export LD_LIBRARY_PATH="${HERE}/usr/lib:${LD_LIBRARY_PATH:-}"
exec "${HERE}/usr/bin/spleen" "$@"
EOF
chmod +x "${APP_DIR}/AppRun"

# 3. appimagetool bereitstellen
mkdir -p "${CACHE_DIR}"
APPIMAGETOOL=""

if command -v appimagetool >/dev/null 2>&1; then
    APPIMAGETOOL="appimagetool"
elif [ -f "${CACHE_DIR}/appimagetool" ]; then
    APPIMAGETOOL="${CACHE_DIR}/appimagetool"
else
    echo "--> 3. Lade appimagetool herunter..."
    curl -sSL -o "${CACHE_DIR}/appimagetool" \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
    chmod +x "${CACHE_DIR}/appimagetool"
    APPIMAGETOOL="${CACHE_DIR}/appimagetool"
fi

# 4. AppImage paketieren
echo "--> 4. Erstelle AppImage..."
export ARCH="x86_64"

# Falls FUSE auf dem System nicht aktiv ist, nutzen wir --appimage-extract-and-run als Fallback
if "${APPIMAGETOOL}" --version >/dev/null 2>&1; then
    "${APPIMAGETOOL}" --no-appstream "${APP_DIR}" "${SCRIPT_DIR}/${OUTPUT_APPIMAGE}"
else
    "${APPIMAGETOOL}" --appimage-extract-and-run --no-appstream "${APP_DIR}" "${SCRIPT_DIR}/${OUTPUT_APPIMAGE}"
fi

chmod +x "${SCRIPT_DIR}/${OUTPUT_APPIMAGE}"
ln -sf "${OUTPUT_APPIMAGE}" "${SCRIPT_DIR}/${APP_NAME}.AppImage"

# Aufräumen
rm -rf "${APP_DIR}"

echo ""
echo "=== ✅ Erfolgreich erstellt! ==="
echo "AppImage Datei: ${SCRIPT_DIR}/${OUTPUT_APPIMAGE}"
echo "Symbolischer Link: ${SCRIPT_DIR}/${APP_NAME}.AppImage"
ls -lh "${SCRIPT_DIR}/${OUTPUT_APPIMAGE}"
