#!/usr/bin/env bash
# Builds the Linux AppImage from the .deb that the Tauri bundler made.
#
# Tauri's own AppImage target runs linuxdeploy, which walks every ELF file in
# the AppDir, including the bundled Java runtime and OCR tools, and fails on
# their private libraries (libjvm.so). The payload already carries its own
# libraries, and WebKitGTK and GTK come from the host (docs/LINUX.md), so the
# AppDir is just the .deb's usr tree plus AppRun, the desktop entry and the
# icon, packed with a pinned appimagetool.
#
# Usage: scripts/build-linux-appimage.sh <path/to/RaioPDF_x_amd64.deb> <out-dir>
set -euo pipefail

APPIMAGETOOL_VERSION=1.9.1
APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

usage="usage: build-linux-appimage.sh <deb> <out-dir>"
deb=$(realpath "${1:?$usage}")
out=${2:?$usage}
mkdir -p "$out"
out=$(realpath "$out")
for tool in dpkg-deb curl sha256sum objcopy; do
  command -v "$tool" >/dev/null 2>&1 || { echo "missing required tool: $tool" >&2; exit 1; }
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

appimagetool="$work/appimagetool"
curl -fsSL --retry 3 -o "$appimagetool" \
  "https://github.com/AppImage/appimagetool/releases/download/${APPIMAGETOOL_VERSION}/appimagetool-x86_64.AppImage"
echo "${APPIMAGETOOL_SHA256}  ${appimagetool}" | sha256sum -c -
chmod +x "$appimagetool"
# No FUSE on CI runners: let the tool extract itself and run.
export APPIMAGE_EXTRACT_AND_RUN=1

# The pinned appimagetool starts with a type-2 AppImage runtime. Reuse it, so
# the build does not fetch the unpinned "continuous" runtime from the network.
offset=$("$appimagetool" --appimage-offset)
head -c "$offset" "$appimagetool" > "$work/runtime"
# Its update-information and signature slots must be empty, or the new image
# would carry appimagetool's update channel.
for section in .upd_info .sha256_sig; do
  objcopy -O binary --only-section="$section" "$work/runtime" "$work/section"
  if [ -n "$(tr -d '\0' < "$work/section")" ]; then
    echo "runtime section $section is not empty" >&2
    exit 1
  fi
done

appdir="$work/RaioPDF.AppDir"
mkdir -p "$appdir"
dpkg-deb -x "$deb" "$appdir"
version=$(dpkg-deb -f "$deb" Version)

desktop=$(find "$appdir/usr/share/applications" -maxdepth 1 -name '*.desktop' | head -1)
test -n "$desktop" || { echo "no desktop entry in $deb" >&2; exit 1; }
exec_name=$(sed -n 's/^Exec=\([^ ]*\).*/\1/p' "$desktop" | head -1)
icon_name=$(sed -n 's/^Icon=//p' "$desktop" | head -1)
test -x "$appdir/usr/bin/$exec_name" || { echo "Exec=$exec_name is not in usr/bin" >&2; exit 1; }
icon=$(find "$appdir/usr/share/icons" -name "${icon_name}.png" | sort -V | tail -1)
test -n "$icon" || { echo "no ${icon_name}.png in $deb" >&2; exit 1; }

cp "$desktop" "$appdir/"
cp "$icon" "$appdir/${icon_name}.png"
ln -s "${icon_name}.png" "$appdir/.DirIcon"
# --raiopdf-mcp starts the MCP connector instead of the app. AI clients reach it
# through the launcher that apps/shell/src-tauri/src/appimage.rs writes; change
# both together.
test -x "$appdir/usr/bin/raiopdf-mcp" || { echo "no raiopdf-mcp in usr/bin" >&2; exit 1; }
cat > "$appdir/AppRun" <<APPRUN
#!/bin/sh
HERE=\$(dirname "\$(readlink -f "\$0")")
if [ "\${1:-}" = "--raiopdf-mcp" ]; then
  shift
  exec "\$HERE/usr/bin/raiopdf-mcp" "\$@"
fi
exec "\$HERE/usr/bin/${exec_name}" "\$@"
APPRUN
chmod +x "$appdir/AppRun"

target="$out/RaioPDF_${version}_amd64.AppImage"
ARCH=x86_64 "$appimagetool" --no-appstream --runtime-file "$work/runtime" "$appdir" "$target"
ls -la "$target"
