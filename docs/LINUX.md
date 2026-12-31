# Linux

RaioPDF builds for Linux x86_64 as a `.deb` and an AppImage. These are unsigned
packages produced by CI, not part of the signed Windows and macOS release set,
and they do not take part in the signed update check.

## Requirements

- x86_64 (amd64). There is no arm64 Linux build.
- glibc 2.35 or newer. The shell, the sidecars and the native OCR tools are
  built on Ubuntu 22.04 and link against its glibc, so that is the floor.
- WebKitGTK 4.1 and GTK 3 (`libwebkit2gtk-4.1-0`, `libgtk-3-0`). The `.deb`
  declares them; the AppImage expects them from the host.

Both packages start on Ubuntu 22.04, 24.04 and 26.04 and on Debian 12 and 13. The
`.deb` also passes the packaged smoke test on each. The AppImage starts on Fedora 45.

Everything else runs from the bundled payload: the Java runtime and the
Stirling-PDF engine, the Node runtime for MCP, and the OCR toolchain (Python,
OCRmyPDF, Tesseract, Ghostscript, qpdf). The engine listens on loopback only.

## Install

From a CI run's artifacts (`raiopdf-linux-x64-deb` or `raiopdf-linux-x64-appimage`):

```bash
sudo apt install ./RaioPDF_<version>_amd64.deb
# or
chmod +x RaioPDF_<version>_amd64.AppImage && ./RaioPDF_<version>_amd64.AppImage
```

The `.deb` puts the launcher in `/usr/bin` and the payload under
`/usr/lib/RaioPDF/payload`. The AppImage carries the same tree inside the image.

An AppImage has no fixed path for the MCP connector: it mounts itself somewhere new
each time it starts and unmounts when RaioPDF closes. So in the AppImage, turning on
"Open Raio to AI" writes a small launcher script to
`~/.local/share/me.macrify.raiopdf/raiopdf-mcp`, and the setup snippets show that
path. The script runs the AppImage with `--raiopdf-mcp`, which starts the connector
instead of the app. Like the app, it needs FUSE to mount the image. RaioPDF rewrites
the script on every start while the setting is on, so after you move the AppImage or
switch to a newer one, open RaioPDF once and your existing AI client setup works
again. With the `.deb`, the snippets show the installed `/usr/bin/raiopdf-mcp`.

## Build

On an x86_64 Linux host with the Tauri prerequisites and a native toolchain
(`build-essential cmake autoconf automake libtool pkg-config nasm patch`), Java 25,
Node 24 with pnpm, and Rust stable:

```bash
pnpm install --frozen-lockfile
pnpm --filter @raiopdf/help-content build
pnpm build:shell:linux-x64
```

The packages land in `target/release/bundle/deb/` and
`target/release/bundle/appimage/`. Tauri builds the `.deb`;
`scripts/build-linux-appimage.sh` then packs the same tree into the AppImage
with a pinned appimagetool, because Tauri's own AppImage step (linuxdeploy)
fails on the bundled Java runtime's private libraries. Payload details are in
`installer/README.md`; pins are in `installer/PINS.linux-x64.env`.

## CI

`.github/workflows/linux-package.yml` runs on demand, and on pushes to `main`
and pull requests that touch the shell, the engine, the payload or the
packaging scripts. It assembles and verifies the payload, builds both
packages and uploads them with the exact Ghostscript sources they were built
from. It then installs the `.deb` and runs `scripts/smoke-packaged-linux.mjs`,
which boots the installed engine host with no environment hints and a plain
`PATH`, checks the loopback status, OCR and PDF/A endpoints, OCRs an image-only
PDF with the bundled `ocrmypdf`, and launches the app under Xvfb.

On glibc 2.41 and newer the engine's PDFium natives ask for an executable
stack, which glibc now refuses by default. The shell starts the engine with
`GLIBC_TUNABLES=glibc.rtld.execstack=2` so they load.

## Known limits

- Word import and export need Microsoft Word, which does not run on Linux.
- Ghostscript is AGPL-3.0; its source for each build (the archive, the pinned
  zlib, libpng and libtiff it is compiled with, and the OpenJPEG patches) is
  uploaded next to the packages as `raiopdf-linux-x64-ghostscript-source`.
