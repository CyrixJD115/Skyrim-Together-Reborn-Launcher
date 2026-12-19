#!/usr/bin/env bash
# Internal to scripts/build.py. Use make-appimage.sh for a standalone build.
set -euo pipefail
cd "$(dirname "$0")/.."

BINARY="${1:?missing Cargo executable}"
OUTPUT="${2:?missing AppImage destination}"
BUILD_VERSION="${3:?missing build version}"
BUILD_DATE="${4:?missing build date}"
TOOLS_DIR="${APPIMAGETOOLS_DIR:-target/appimage-tools}"
ARCH="${APPIMAGE_ARCH:-x86_64}"

mkdir -p "$TOOLS_DIR"
LINUXDEPLOY="$TOOLS_DIR/linuxdeploy-$ARCH.AppImage"
APPIMAGETOOL="$TOOLS_DIR/appimagetool-$ARCH.AppImage"
fetch() { # fetch <url> <dest>
    [ -x "$2" ] && return 0
    echo "downloading $(basename "$2")…"
    curl -fL --retry 3 -o "$2" "$1"
    chmod +x "$2"
}
fetch "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$ARCH.AppImage" "$LINUXDEPLOY"
fetch "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage" "$APPIMAGETOOL"

APPDIR="$(dirname "$OUTPUT")/STR-Launcher.AppDir"
mkdir -p "$APPDIR/usr/bin" \
         "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
         "$APPDIR/usr/share/icons/hicolor/512x512/apps" \
         "$APPDIR/usr/share/metainfo"

cp "$BINARY" "$APPDIR/usr/bin/str-launcher"
cp assets/io.github.cyrixjd.str-launcher.desktop "$APPDIR/usr/share/applications/"
cp assets/icon-512.png "$APPDIR/usr/share/icons/hicolor/512x512/apps/str-launcher.png"
cp assets/icon.png     "$APPDIR/usr/share/icons/hicolor/256x256/apps/str-launcher.png"
cat > "$APPDIR/usr/share/metainfo/io.github.cyrixjd.str-launcher.appdata.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>io.github.cyrixjd.str-launcher</id>
  <name>STR Launcher</name>
  <summary>One-click installer and launcher for Skyrim Together Reborn</summary>
  <metadata_license>MIT</metadata_license>
  <project_license>MIT</project_license>
  <url type="homepage">https://github.com/CyrixJD115/Skyrim-Together-Reborn-Launcher</url>
  <launchable type="desktop-id">io.github.cyrixjd.str-launcher.desktop</launchable>
  <description><p>Finds your Skyrim Special Edition install, downloads and installs Skyrim Together Reborn with all prerequisites, and launches you into a multiplayer session — on Windows and Linux.</p></description>
  <releases><release version="$BUILD_VERSION" date="$BUILD_DATE"/></releases>
</component>
EOF

# Bundles non-base shared libs (wayland/xkbcommon/…) next to the binary and
# sets RPATH so the AppImage runs on any distro; GL stays on the system
# (it is driver-specific and must not be bundled).
"$LINUXDEPLOY" \
    --appdir "$APPDIR" \
    -e "$APPDIR/usr/bin/str-launcher" \
    -d "$APPDIR/usr/share/applications/io.github.cyrixjd.str-launcher.desktop" \
    -i "$APPDIR/usr/share/icons/hicolor/512x512/apps/str-launcher.png" \
    --exclude-library "libGL.so*" \
    --exclude-library "libEGL.so*" \
    --exclude-library "libgallium*"

# Build the AppImage ourselves with an explicit output path (the linuxdeploy
# appimage plugin runs appimagetool from its own temp CWD and the output can
# be lost there). Needs FUSE (libfuse2) — e.g. `apt-get install libfuse2` on CI.
"$APPIMAGETOOL" "$APPDIR" "$OUTPUT" 1>&2
