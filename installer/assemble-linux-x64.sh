#!/usr/bin/env bash
set -Eeuo pipefail

# RaioPDF Linux x86_64 payload assembler.
#
# Mirrors installer/assemble-macos-arm64.sh. The native OCR stack (Ghostscript,
# qpdf, Tesseract + Leptonica + image libs + zlib) is BUILT FROM PINNED SOURCE
# into self-contained x86_64 binaries that link only the glibc base libraries
# (libc, libm, libpthread, libdl, librt) and libgcc_s; the C++ runtime is linked
# statically. The bundled Python comes from python-build-standalone (relocatable
# by design, $ORIGIN rpath). Distribution packages are only a source of build
# TOOLS (gcc, cmake, autotools, nasm), never of linked libraries. See
# PINS.linux-x64.env and docs/LINUX.md.

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)

# shellcheck source=PINS.linux-x64.env
source "${RAIOPDF_PINS_FILE:-$SCRIPT_DIR/PINS.linux-x64.env}"

TARGET_PLATFORM=${RAIOPDF_PLATFORM:-${PAYLOAD_PLATFORM:-linux-x64}}
if [[ "$TARGET_PLATFORM" != "linux-x64" ]]; then
  echo "assemble-linux-x64: expected linux-x64, got $TARGET_PLATFORM." >&2
  exit 1
fi

# jpdfium native platform token for the Stirling engine build (see
# engine/build.sh and engine/verify-live.sh). Same spelling as the payload id.
ENGINE_PLATFORM=linux-x64

PAYLOAD_DIR=${RAIOPDF_PAYLOAD_DIR:-"$REPO_ROOT/apps/shell/src-tauri/payload/linux-x64"}
PAYLOAD_MANIFEST="RAIOPDF-PAYLOAD-MANIFEST.tsv"
CACHE_DIR=${RAIOPDF_PAYLOAD_CACHE:-"$SCRIPT_DIR/.payload-cache/linux-x64"}
DOWNLOAD_DIR="$CACHE_DIR/downloads"
WORK_DIR="$CACHE_DIR/work"
PREFIX_ROOT="$CACHE_DIR/prefix"
REQ_FILE="$REPO_ROOT/$OCRMYPDF_REQUIREMENTS"

# Same layout as macOS: both are Unix payloads resolved by the same
# engine-sidecar-core candidates (RuntimePlatform::Unix).
REQUIRED_PAYLOAD_FILES=(
  "jre/bin/java"
  "engine/stirling.jar"
  "mcp/app/index.mjs"
  "mcp/node/bin/node"
  "mcp/node/LICENSE"
  "ocr/THIRD-PARTY-PYTHON.md"
  "ocr/ocrmypdf"
  "ocr/raiopdf-ocr-progress"
  "ocr/raiopdf_ocr_progress.py"
  "ocr/raiopdf_ocr_progress_plugin.py"
  "ocr/python/bin/python3"
  "ocr/tesseract/bin/tesseract"
  "ocr/tesseract/share/tessdata/eng.traineddata"
  "ocr/gs/bin/gs"
  "ocr/gs/lib/PDFA_def.ps"
  "ocr/gs/iccprofiles/srgb.icc"
  "ocr/qpdf/bin/qpdf"
  "legal/THIRD-PARTY-NOTICES.txt"
  "legal/COMPONENT-MANIFEST.json"
  "legal/RELEASE-SOURCE-CORRESPONDENCE.md"
  "legal/RAIOPDF-LICENSE-NOTICES.txt"
  "legal/source-offers/GHOSTSCRIPT-SOURCE-OFFER.txt"
  "legal/licenses/GPL-3.0.txt"
  "legal/licenses/AGPL-3.0.txt"
  "legal/licenses/MPL-2.0.txt"
)

# Shared libraries a source-built native tool may depend on. These ship with
# every glibc distribution; anything else (libz, libpng, libstdc++, ...) must be
# linked statically so the payload does not depend on the user's packages.
ALLOWED_SYSTEM_LIBS=(
  "libc.so.6"
  "libm.so.6"
  "libpthread.so.0"
  "libdl.so.2"
  "librt.so.1"
  "libgcc_s.so.1"
  "ld-linux-x86-64.so.2"
)

MODE=assemble
case "${1:-}" in
  "")
    ;;
  --verify)
    MODE=verify
    shift
    ;;
  *)
    echo "Usage: $0 [--verify]" >&2
    exit 2
    ;;
esac
if [[ "$#" -ne 0 ]]; then
  echo "Usage: $0 [--verify]" >&2
  exit 2
fi

NCPU=$(nproc 2>/dev/null || echo 4)

need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "Missing required command: $1${2:+ ($2)}" >&2
    exit 1
  fi
}

sha256_file() {
  sha256sum "$1" | awk '{print $1}'
}

# Host python used only for orchestration (writing the Python notice file).
find_host_python() {
  local candidate
  for candidate in python3 python; do
    if command -v "$candidate" >/dev/null 2>&1 &&
      "$candidate" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 9) else 1)' >/dev/null 2>&1; then
      command -v "$candidate"
      return
    fi
  done
  echo "Missing a host python3 (>=3.9) for payload notices." >&2
  exit 1
}

download_verified() {
  local name=$1 url=$2 expected_sha=$3
  local output="$DOWNLOAD_DIR/$name"
  if [[ -f "$output" ]] && [[ "$(sha256_file "$output")" == "$expected_sha" ]]; then
    printf 'Using cached %s\n' "$name" >&2
    printf '%s\n' "$output"
    return
  fi
  rm -f -- "$output"
  curl -fL --retry 3 --retry-delay 2 -o "$output" "$url"
  local actual_sha
  actual_sha=$(sha256_file "$output")
  if [[ "$actual_sha" != "$expected_sha" ]]; then
    echo "Checksum mismatch for $name" >&2
    echo "  expected: $expected_sha" >&2
    echo "  actual:   $actual_sha" >&2
    exit 1
  fi
  printf '%s\n' "$output"
}

extract_tarball() {
  local archive=$1 dest=$2
  rm -rf -- "$dest"
  mkdir -p -- "$dest"
  tar -xf "$archive" -C "$dest"
}

single_child_dir() {
  local dir=$1 count first
  count=$(find "$dir" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' ')
  if [[ "$count" == "1" ]]; then
    first=$(find "$dir" -mindepth 1 -maxdepth 1 -print -quit)
    if [[ -d "$first" ]]; then
      printf '%s\n' "$first"
      return
    fi
  fi
  printf '%s\n' "$dir"
}

# ---------------------------------------------------------------------------
# Native OCR toolchain, built from pinned source into $PREFIX_ROOT/*.
# Each builder is guarded: if its product already exists (or runs), the rebuild
# is skipped so re-runs after a later failure stay fast. Every builder clears
# the inherited pkg-config search path so a distribution -dev package on the
# build host (the Tauri prerequisites pull in libpng-dev, libjpeg-dev, zlib1g-dev
# and friends) is never linked into a shipped binary.
# ---------------------------------------------------------------------------

PREFIX_ZLIB="$PREFIX_ROOT/zlib"
PREFIX_JPEG="$PREFIX_ROOT/jpeg"
PREFIX_PNG="$PREFIX_ROOT/png"
PREFIX_TIFF="$PREFIX_ROOT/tiff"
PREFIX_LEPT="$PREFIX_ROOT/lept"
PREFIX_GS="$PREFIX_ROOT/gs"
PREFIX_QPDF="$PREFIX_ROOT/qpdf"
PREFIX_TESS="$PREFIX_ROOT/tess"

# Position-independent objects so the static archives link into the default
# PIE executables of modern GCC.
NATIVE_CFLAGS="-O2 -fPIC"

build_zlib() {
  if [[ -f "$PREFIX_ZLIB/lib/libz.a" ]]; then
    echo "Using cached zlib static build" >&2
    return
  fi
  local src work
  src=$(download_verified "zlib-$ZLIB_VERSION.tar.gz" "$ZLIB_SOURCE_URL" "$ZLIB_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/zlib"
  work=$(single_child_dir "$WORK_DIR/zlib")
  rm -rf -- "$PREFIX_ZLIB"
  ( cd "$work"
    CFLAGS="$NATIVE_CFLAGS" ./configure --prefix="$PREFIX_ZLIB" --static
    make -j"$NCPU"
    make install )
}

build_libjpeg_turbo() {
  if [[ -f "$PREFIX_JPEG/lib/libjpeg.a" ]]; then
    echo "Using cached libjpeg-turbo static build" >&2
    return
  fi
  local src work
  src=$(download_verified "libjpeg-turbo-$LIBJPEG_TURBO_VERSION.tar.gz" "$LIBJPEG_TURBO_SOURCE_URL" "$LIBJPEG_TURBO_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/jpeg"
  work=$(single_child_dir "$WORK_DIR/jpeg")
  rm -rf -- "$PREFIX_JPEG" "$WORK_DIR/jpeg-build"
  # REQUIRE_SIMD makes a missing nasm a build error instead of a silent,
  # much slower non-SIMD library.
  cmake -S "$work" -B "$WORK_DIR/jpeg-build" \
    -DCMAKE_BUILD_TYPE=Release -DENABLE_SHARED=0 -DENABLE_STATIC=1 \
    -DREQUIRE_SIMD=1 \
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_INSTALL_PREFIX="$PREFIX_JPEG"
  cmake --build "$WORK_DIR/jpeg-build" -j"$NCPU"
  cmake --install "$WORK_DIR/jpeg-build"
}

build_libpng() {
  if [[ -f "$PREFIX_PNG/lib/libpng16.a" ]]; then
    echo "Using cached libpng static build" >&2
    return
  fi
  build_zlib
  local src work
  src=$(download_verified "libpng-$LIBPNG_VERSION.tar.xz" "$LIBPNG_SOURCE_URL" "$LIBPNG_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/png"
  work=$(single_child_dir "$WORK_DIR/png")
  rm -rf -- "$PREFIX_PNG"
  ( cd "$work"
    export PKG_CONFIG_LIBDIR="$PREFIX_ZLIB/lib/pkgconfig"
    export PKG_CONFIG_PATH=""
    ./configure --prefix="$PREFIX_PNG" --disable-shared --enable-static --with-pic \
      CFLAGS="$NATIVE_CFLAGS" \
      CPPFLAGS="-I$PREFIX_ZLIB/include" LDFLAGS="-L$PREFIX_ZLIB/lib"
    make -j"$NCPU"
    make install )
}

build_libtiff() {
  if [[ -f "$PREFIX_TIFF/lib/libtiff.a" ]]; then
    echo "Using cached libtiff static build" >&2
    return
  fi
  build_zlib
  build_libjpeg_turbo
  local src work
  src=$(download_verified "tiff-$LIBTIFF_VERSION.tar.gz" "$LIBTIFF_SOURCE_URL" "$LIBTIFF_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/tiff"
  work=$(single_child_dir "$WORK_DIR/tiff")
  rm -rf -- "$PREFIX_TIFF"
  # Every optional codec is disabled explicitly: autoconf would otherwise link
  # whatever liblzma/libzstd/libwebp/libdeflate/libLerc the build host has.
  ( cd "$work"
    export PKG_CONFIG_LIBDIR="$PREFIX_JPEG/lib/pkgconfig:$PREFIX_ZLIB/lib/pkgconfig"
    export PKG_CONFIG_PATH=""
    ./configure --prefix="$PREFIX_TIFF" --disable-shared --enable-static --with-pic \
      --disable-lzma --disable-zstd --disable-webp --disable-jbig \
      --disable-libdeflate --disable-lerc --disable-cxx \
      --with-zlib-include-dir="$PREFIX_ZLIB/include" --with-zlib-lib-dir="$PREFIX_ZLIB/lib" \
      --with-jpeg-include-dir="$PREFIX_JPEG/include" --with-jpeg-lib-dir="$PREFIX_JPEG/lib" \
      CFLAGS="$NATIVE_CFLAGS" \
      CPPFLAGS="-I$PREFIX_JPEG/include -I$PREFIX_ZLIB/include" \
      LDFLAGS="-L$PREFIX_JPEG/lib -L$PREFIX_ZLIB/lib"
    make -j"$NCPU"
    make install )
}

build_leptonica() {
  if [[ -f "$PREFIX_LEPT/lib/libleptonica.a" ]]; then
    echo "Using cached leptonica static build" >&2
    return
  fi
  local src work
  src=$(download_verified "leptonica-$LEPTONICA_VERSION.tar.gz" "$LEPTONICA_SOURCE_URL" "$LEPTONICA_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/lept"
  work=$(single_child_dir "$WORK_DIR/lept")
  rm -rf -- "$PREFIX_LEPT"
  # LIBS supplies the static archives' own dependencies so configure's link
  # probes for -lpng/-ltiff succeed against the static builds.
  ( cd "$work"
    export PKG_CONFIG_LIBDIR="$PREFIX_PNG/lib/pkgconfig:$PREFIX_JPEG/lib/pkgconfig:$PREFIX_TIFF/lib/pkgconfig:$PREFIX_ZLIB/lib/pkgconfig"
    export PKG_CONFIG_PATH=""
    export PKG_CONFIG="pkg-config --static"
    ./configure --prefix="$PREFIX_LEPT" --disable-shared --enable-static --with-pic \
      --without-giflib --without-libwebp --without-libwebpmux --without-libopenjpeg \
      CFLAGS="$NATIVE_CFLAGS" \
      CPPFLAGS="-I$PREFIX_PNG/include -I$PREFIX_JPEG/include -I$PREFIX_TIFF/include -I$PREFIX_ZLIB/include" \
      LDFLAGS="-L$PREFIX_PNG/lib -L$PREFIX_JPEG/lib -L$PREFIX_TIFF/lib -L$PREFIX_ZLIB/lib" \
      LIBS="-ljpeg -lz -lm"
    make -j"$NCPU"
    make install )
}

build_tesseract() {
  if [[ -x "$PREFIX_TESS/bin/tesseract" ]] && "$PREFIX_TESS/bin/tesseract" --version >/dev/null 2>&1; then
    echo "Using cached tesseract build" >&2
    return
  fi
  build_zlib
  build_libjpeg_turbo
  build_libpng
  build_libtiff
  build_leptonica
  local src work
  src=$(download_verified "tesseract-$TESSERACT_VERSION.tar.gz" "$TESSERACT_SOURCE_URL" "$TESSERACT_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/tess"
  work=$(single_child_dir "$WORK_DIR/tess")
  rm -rf -- "$PREFIX_TESS"
  # The C++ runtime is linked statically by putting the flags in CXX itself:
  # libtool drops -static-libstdc++ from LDFLAGS but never rewrites the compiler
  # command. Without this the binary would need the build host's newer
  # libstdc++ (GLIBCXX symbol versions) at runtime.
  ( cd "$work"
    ./autogen.sh
    export PKG_CONFIG_LIBDIR="$PREFIX_LEPT/lib/pkgconfig:$PREFIX_PNG/lib/pkgconfig:$PREFIX_JPEG/lib/pkgconfig:$PREFIX_TIFF/lib/pkgconfig:$PREFIX_ZLIB/lib/pkgconfig"
    export PKG_CONFIG_PATH=""
    export PKG_CONFIG="pkg-config --static"
    ./configure --prefix="$PREFIX_TESS" --disable-shared --enable-static \
      --without-curl --without-archive --without-tensorflow --disable-openmp \
      --disable-doc \
      CC="gcc -static-libgcc" \
      CXX="g++ -static-libstdc++ -static-libgcc" \
      CFLAGS="$NATIVE_CFLAGS" CXXFLAGS="$NATIVE_CFLAGS" \
      CPPFLAGS="-I$PREFIX_LEPT/include/leptonica -I$PREFIX_PNG/include -I$PREFIX_JPEG/include -I$PREFIX_TIFF/include -I$PREFIX_ZLIB/include" \
      LDFLAGS="-L$PREFIX_LEPT/lib -L$PREFIX_PNG/lib -L$PREFIX_JPEG/lib -L$PREFIX_TIFF/lib -L$PREFIX_ZLIB/lib" \
      LIBS="-ltiff -lpng16 -ljpeg -lz -lm"
    make -j"$NCPU"
    make install )
}

# Puts a pinned source release in place of the copy of the same library
# that ships inside the Ghostscript archive. Ghostscript compiles whatever source
# sits in that folder, so this is how it comes to use the pinned release. The
# archive is the same pinned download (URL and SHA256) the library's own builder
# uses.
gs_use_pinned_source() {
  local gs_tree=$1 dir=$2 name=$3 url=$4 sha=$5
  local archive staged
  [[ -d "$gs_tree/$dir" ]] || { echo "Ghostscript's source tree has no $dir folder to replace." >&2; exit 1; }
  archive=$(download_verified "$name" "$url" "$sha")
  extract_tarball "$archive" "$WORK_DIR/gs-pinned/$dir"
  staged=$(single_child_dir "$WORK_DIR/gs-pinned/$dir")
  rm -rf -- "$gs_tree/$dir"
  mv -- "$staged" "$gs_tree/$dir"
}

# Fails unless every version string of a library found in a binary is
# the expected one (pattern: a grep -E pattern matching any version's string).
gs_assert_linked_version() {
  local binary=$1 label=$2 pattern=$3 expected=$4 found
  found=$(grep -a -o -E -- "$pattern" "$binary" | sort -u || true)
  if [[ "$found" != "$expected" ]]; then
    echo "$binary: expected only '$expected' for $label, found: ${found:-nothing}" >&2
    exit 1
  fi
  printf '%s: built with %s\n' "$(basename -- "$binary")" "$(printf '%s' "$expected" | sed 's/^ *//')" >&2
}

build_ghostscript() {
  local icc_dest="$PREFIX_GS/share/ghostscript/$GHOSTSCRIPT_VERSION/iccprofiles/srgb.icc"
  if [[ -x "$PREFIX_GS/bin/gs" && -f "$icc_dest" ]] && "$PREFIX_GS/bin/gs" -v >/dev/null 2>&1; then
    echo "Using cached ghostscript build" >&2
    return
  fi
  local src work
  src=$(download_verified "ghostscript-$GHOSTSCRIPT_VERSION.tar.xz" "$GHOSTSCRIPT_SOURCE_URL" "$GHOSTSCRIPT_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/gs"
  work=$(single_child_dir "$WORK_DIR/gs")
  rm -rf -- "$PREFIX_GS"
  # Ghostscript builds against the pinned zlib, libpng and libtiff
  # releases (the same pins Tesseract's libraries are built from), not the older
  # copies inside its own archive. It keeps its own JPEG library: its build
  # needs libtiff and the JPEG library to come from the same place, and it
  # compiles its JPEG copy with a setting some PDF files need.
  gs_use_pinned_source "$work" zlib "zlib-$ZLIB_VERSION.tar.gz" "$ZLIB_SOURCE_URL" "$ZLIB_SOURCE_SHA256"
  gs_use_pinned_source "$work" libpng "libpng-$LIBPNG_VERSION.tar.xz" "$LIBPNG_SOURCE_URL" "$LIBPNG_SOURCE_SHA256"
  gs_use_pinned_source "$work" tiff "tiff-$LIBTIFF_VERSION.tar.gz" "$LIBTIFF_SOURCE_URL" "$LIBTIFF_SOURCE_SHA256"
  grep -Fq "#define ZLIB_VERSION \"$ZLIB_VERSION\"" "$work/zlib/zlib.h" \
    || { echo "Ghostscript's zlib folder is not zlib $ZLIB_VERSION." >&2; exit 1; }
  grep -Fq "#define PNG_LIBPNG_VER_STRING \"$LIBPNG_VERSION\"" "$work/libpng/png.h" \
    || { echo "Ghostscript's libpng folder is not libpng $LIBPNG_VERSION." >&2; exit 1; }
  [[ "$(tr -d '[:space:]' < "$work/tiff/VERSION")" == "$LIBTIFF_VERSION" ]] \
    || { echo "Ghostscript's tiff folder is not libtiff $LIBTIFF_VERSION." >&2; exit 1; }
  # Upstream OpenJPEG fixes that are in no OpenJPEG release yet, applied
  # to Ghostscript's OpenJPEG copy. Each patch file is checked against its pin.
  need patch "apply the pinned OpenJPEG patches"
  local n patch_name patch_sha
  for n in 1 2; do
    patch_name="GHOSTSCRIPT_OPENJPEG_PATCH_$n"; patch_name=${!patch_name}
    patch_sha="GHOSTSCRIPT_OPENJPEG_PATCH_${n}_SHA256"; patch_sha=${!patch_sha}
    if [[ "$(sha256_file "$SCRIPT_DIR/ghostscript-patches/$patch_name")" != "$patch_sha" ]]; then
      echo "Checksum mismatch for ghostscript-patches/$patch_name" >&2
      exit 1
    fi
    patch -p1 -d "$work/openjpeg" < "$SCRIPT_DIR/ghostscript-patches/$patch_name"
  done
  # Ghostscript's configure prefers the third-party source trees in its source
  # folder (jpeg, libpng, zlib, lcms2mt, freetype, openjpeg, jbig2dec, tiff);
  # clear compiler/pkg-config env and turn off every optional system
  # integration so nothing from the build host is linked.
  ( cd "$work"
    unset PKG_CONFIG_PATH PKG_CONFIG CPPFLAGS LDFLAGS CFLAGS CXXFLAGS CC CXX LIBS
    export PKG_CONFIG_LIBDIR=""
    ./configure --prefix="$PREFIX_GS" \
      --disable-cups --disable-dbus --disable-gtk --without-x \
      --without-tesseract --with-libpaper=no --disable-fontconfig \
      --without-libidn
    # The build must use the source folders above, not a library from
    # the build host.
    local share
    for share in SHARE_ZLIB SHARE_LIBPNG SHARE_LIBTIFF SHARE_JPEG; do
      grep -Eq "^$share=0\$" Makefile \
        || { echo "Ghostscript's configure did not choose its source folder for $share:" >&2; grep -E "^$share=" Makefile >&2 || true; exit 1; }
    done
    # Ghostscript compiles everything as C90 and stops on a variable
    # declared after a statement. libtiff from 4.7.1 on is written as C99, so
    # that one stop is lifted for the libtiff files only.
    grep -Eq '^TIFF_CFLAGS=' Makefile \
      || { echo "Ghostscript's Makefile has no TIFF_CFLAGS line" >&2; exit 1; }
    sed -i -E 's/^(TIFF_CFLAGS=.*)$/\1 -Wno-error=declaration-after-statement/' Makefile
    make -j"$NCPU"
    make install )
  # The built gs must carry the pinned releases and no other version
  # of them. Each library leaves its version string in the binary.
  gs_assert_linked_version "$PREFIX_GS/bin/gs" zlib ' deflate [0-9][0-9.]* Copyright' " deflate $ZLIB_VERSION Copyright"
  gs_assert_linked_version "$PREFIX_GS/bin/gs" libpng ' libpng version [0-9][0-9.]*' " libpng version $LIBPNG_VERSION"
  gs_assert_linked_version "$PREFIX_GS/bin/gs" libtiff 'LIBTIFF, Version [0-9][0-9.]*' "LIBTIFF, Version $LIBTIFF_VERSION"
  # Ghostscript bakes its ICC profiles into %rom% and does not install them as
  # files, but the engine's PDF/A path needs srgb.icc on disk (PDFA_def.ps opens
  # it by relative name). Persist it from the source tree.
  mkdir -p "$PREFIX_GS/share/ghostscript/$GHOSTSCRIPT_VERSION/iccprofiles"
  cp "$work/iccprofiles/srgb.icc" "$PREFIX_GS/share/ghostscript/$GHOSTSCRIPT_VERSION/iccprofiles/srgb.icc"
}

build_qpdf() {
  if [[ -x "$PREFIX_QPDF/bin/qpdf" ]] && "$PREFIX_QPDF/bin/qpdf" --version >/dev/null 2>&1; then
    echo "Using cached qpdf build" >&2
    return
  fi
  build_zlib
  build_libjpeg_turbo
  local src work
  src=$(download_verified "qpdf-$QPDF_VERSION.tar.gz" "$QPDF_SOURCE_URL" "$QPDF_SOURCE_SHA256")
  extract_tarball "$src" "$WORK_DIR/qpdf"
  work=$(single_child_dir "$WORK_DIR/qpdf")
  rm -rf -- "$PREFIX_QPDF" "$WORK_DIR/qpdf-build"
  # Pin pkg-config and CMake's search to ONLY our static libjpeg-turbo and zlib
  # so qpdf never picks up the host's libjpeg.so or libz.so. Native crypto only.
  ( export PKG_CONFIG_LIBDIR="$PREFIX_JPEG/lib/pkgconfig:$PREFIX_ZLIB/lib/pkgconfig"
    export PKG_CONFIG_PATH=""
    cmake -S "$work" -B "$WORK_DIR/qpdf-build" -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_PREFIX_PATH="$PREFIX_JPEG;$PREFIX_ZLIB" \
      -DZLIB_ROOT="$PREFIX_ZLIB" -DZLIB_USE_STATIC_LIBS=ON \
      -DREQUIRE_CRYPTO_NATIVE=1 -DUSE_IMPLICIT_CRYPTO=0 \
      -DBUILD_STATIC_LIBS=1 -DBUILD_SHARED_LIBS=0 \
      -DINSTALL_MANUAL=0 -DBUILD_DOC=0 \
      -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
      -DCMAKE_INSTALL_LIBDIR=lib \
      -DCMAKE_EXE_LINKER_FLAGS="-static-libstdc++ -static-libgcc" \
      -DCMAKE_INSTALL_PREFIX="$PREFIX_QPDF"
    cmake --build "$WORK_DIR/qpdf-build" -j"$NCPU"
    cmake --install "$WORK_DIR/qpdf-build" )
}

# Fail the build if a source-built tool depends on a shared library outside the
# glibc base set, or carries an RPATH/RUNPATH pointing into the build cache.
assert_self_contained_elf() {
  local binary=$1 needed lib allowed ok
  needed=$(readelf -d "$binary" | awk '/\(NEEDED\)/ { gsub(/[\[\]]/, "", $5); print $5 }')
  for lib in $needed; do
    ok=false
    for allowed in "${ALLOWED_SYSTEM_LIBS[@]}"; do
      if [[ "$lib" == "$allowed" ]]; then
        ok=true
        break
      fi
    done
    if [[ "$ok" != true ]]; then
      echo "$binary links $lib, which is not part of the glibc base system." >&2
      echo "Link it statically (see the builder for this tool)." >&2
      exit 1
    fi
  done
  if readelf -d "$binary" | grep -E '\((RPATH|RUNPATH)\)' | grep -F "$CACHE_DIR" >/dev/null; then
    echo "$binary carries an RPATH/RUNPATH into the build cache:" >&2
    readelf -d "$binary" | grep -E '\((RPATH|RUNPATH)\)' >&2
    exit 1
  fi
  local glibc_floor
  glibc_floor=$(objdump -T "$binary" 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1 || true)
  printf '%s: NEEDED [%s], highest symbol version %s\n' \
    "$(basename -- "$binary")" "$(echo "$needed" | tr '\n' ' ' | sed 's/ $//')" "${glibc_floor:-none}" >&2
}

stage_native_ocr_tools() {
  build_ghostscript
  build_qpdf
  build_tesseract

  mkdir -p -- "$PAYLOAD_DIR/ocr/gs/bin" "$PAYLOAD_DIR/ocr/qpdf/bin" \
    "$PAYLOAD_DIR/ocr/tesseract/bin" "$PAYLOAD_DIR/ocr/tesseract/share/tessdata"
  cp -- "$PREFIX_GS/bin/gs" "$PAYLOAD_DIR/ocr/gs/bin/gs"
  # PDF/A conversion resources the engine copies into its work dir: the sRGB
  # output-intent profile and the stock PDF/A definition (found relative to gs).
  mkdir -p "$PAYLOAD_DIR/ocr/gs/lib" "$PAYLOAD_DIR/ocr/gs/iccprofiles"
  cp -- "$PREFIX_GS/share/ghostscript/$GHOSTSCRIPT_VERSION/lib/PDFA_def.ps" "$PAYLOAD_DIR/ocr/gs/lib/PDFA_def.ps"
  cp -- "$PREFIX_GS/share/ghostscript/$GHOSTSCRIPT_VERSION/iccprofiles/srgb.icc" "$PAYLOAD_DIR/ocr/gs/iccprofiles/srgb.icc"
  cp -- "$PREFIX_QPDF/bin/qpdf" "$PAYLOAD_DIR/ocr/qpdf/bin/qpdf"
  cp -- "$PREFIX_TESS/bin/tesseract" "$PAYLOAD_DIR/ocr/tesseract/bin/tesseract"
  chmod 755 "$PAYLOAD_DIR/ocr/gs/bin/gs" "$PAYLOAD_DIR/ocr/qpdf/bin/qpdf" \
    "$PAYLOAD_DIR/ocr/tesseract/bin/tesseract"

  local tool
  for tool in "$PAYLOAD_DIR/ocr/gs/bin/gs" "$PAYLOAD_DIR/ocr/qpdf/bin/qpdf" \
    "$PAYLOAD_DIR/ocr/tesseract/bin/tesseract"; do
    assert_self_contained_elf "$tool"
  done

  # Tesseract needs its installed tessdata tree (configs/hocr, tessconfigs, pdf.ttf)
  # alongside the language data: OCRmyPDF invokes tesseract with the `hocr`/`pdf`
  # configs, which live under share/tessdata/configs.
  cp -R "$PREFIX_TESS/share/tessdata/". "$PAYLOAD_DIR/ocr/tesseract/share/tessdata/"
  local tessdata
  tessdata=$(download_verified "tessdata-fast-$TESSDATA_FAST_VERSION-eng.traineddata" "$TESSDATA_ENG_URL" "$TESSDATA_ENG_SHA256")
  cp -- "$tessdata" "$PAYLOAD_DIR/ocr/tesseract/share/tessdata/eng.traineddata"
}

# ---------------------------------------------------------------------------
# Relocatable runtime staging.
# ---------------------------------------------------------------------------

install_jre() {
  local jre_tar extract_dir home_dir
  jre_tar=$(download_verified "temurin-jre-$TEMURIN_JRE_VERSION-x64-linux.tar.gz" "$TEMURIN_JRE_URL" "$TEMURIN_JRE_SHA256")
  extract_dir="$WORK_DIR/jre"
  extract_tarball "$jre_tar" "$extract_dir"
  # The Linux archive unpacks a single jdk-<version>-jre/ directory that is the
  # Java home itself (no Contents/Home as on macOS).
  home_dir=$(single_child_dir "$extract_dir")
  if [[ ! -x "$home_dir/bin/java" ]]; then
    echo "Could not find bin/java in the Temurin JRE archive." >&2
    exit 1
  fi
  rm -rf -- "$PAYLOAD_DIR/jre"
  mkdir -p -- "$PAYLOAD_DIR/jre"
  cp -R "$home_dir"/. "$PAYLOAD_DIR/jre"/
}

install_node_runtime() {
  local node_tar extract_dir node_root
  node_tar=$(download_verified "node-v$NODE_RUNTIME_VERSION-linux-x64.tar.gz" "$NODE_RUNTIME_URL" "$NODE_RUNTIME_SHA256")
  extract_dir="$WORK_DIR/node"
  extract_tarball "$node_tar" "$extract_dir"
  node_root=$(single_child_dir "$extract_dir")
  rm -rf -- "$PAYLOAD_DIR/mcp/node"
  mkdir -p -- "$PAYLOAD_DIR/mcp/node/bin"
  cp -- "$node_root/bin/node" "$PAYLOAD_DIR/mcp/node/bin/node"
  cp -- "$node_root/LICENSE" "$PAYLOAD_DIR/mcp/node/LICENSE"
  chmod 755 "$PAYLOAD_DIR/mcp/node/bin/node"
}

install_python_ocrmypdf() {
  local py_tar extract_dir python_dir site_packages
  py_tar=$(download_verified "cpython-$PYTHON_STANDALONE_VERSION-$PYTHON_STANDALONE_RELEASE-x86_64-unknown-linux-gnu-install_only.tar.gz" "$PYTHON_STANDALONE_URL" "$PYTHON_STANDALONE_SHA256")
  extract_dir="$WORK_DIR/python"
  extract_tarball "$py_tar" "$extract_dir"
  # python-build-standalone install_only unpacks a single top-level "python" dir.
  python_dir="$PAYLOAD_DIR/ocr/python"
  rm -rf -- "$python_dir"
  mkdir -p -- "$(dirname -- "$python_dir")"
  cp -R "$extract_dir/python" "$python_dir"

  site_packages="$python_dir/lib/python$PYTHON_VERSION/site-packages"
  "$python_dir/bin/python3" -m ensurepip --upgrade >/dev/null 2>&1 || true
  # Install OCRmyPDF + hash-pinned deps directly into the bundled interpreter.
  "$python_dir/bin/python3" -m pip install \
    --no-input --disable-pip-version-check \
    --no-compile --require-hashes --only-binary=:all: \
    -r "$REQ_FILE"

  # POSIX launcher: run the bundled interpreter's ocrmypdf module. The engine
  # adds the bundled tesseract/gs dirs to PATH before invoking this. TESSDATA_PREFIX
  # is set here because the source-built tesseract bakes in an absolute build-time
  # tessdata path; the PathOps OCR lane (unlike the Stirling lane) does not export it.
  # Leptonica's macOS-only /tmp rewrite does not exist on Linux, so unlike the
  # macOS launcher there is no TMPDIR adjustment here.
  cat >"$PAYLOAD_DIR/ocr/ocrmypdf" <<'EOF'
#!/bin/sh
DIR="$(cd "$(dirname "$0")" && pwd)"
export PYTHONHOME="$DIR/python"
export PYTHONDONTWRITEBYTECODE=1
export TESSDATA_PREFIX="$DIR/tesseract/share/tessdata"
# `-B` is intentionally redundant with PYTHONDONTWRITEBYTECODE: an installed
# package lives in a read-only system directory (/usr/lib or a mounted AppImage),
# and the payload manifest must keep describing the bytes that shipped.
exec "$DIR/python/bin/python3" -B -m ocrmypdf "$@"
EOF
  chmod 755 "$PAYLOAD_DIR/ocr/ocrmypdf"

  cp "$REPO_ROOT/installer/ocr/raiopdf_ocr_progress.py" "$PAYLOAD_DIR/ocr/raiopdf_ocr_progress.py"
  cp "$REPO_ROOT/installer/ocr/raiopdf_ocr_progress_plugin.py" "$PAYLOAD_DIR/ocr/raiopdf_ocr_progress_plugin.py"
  cat >"$PAYLOAD_DIR/ocr/raiopdf-ocr-progress" <<'EOF'
#!/bin/sh
DIR="$(cd "$(dirname "$0")" && pwd)"
export PYTHONHOME="$DIR/python"
export PYTHONDONTWRITEBYTECODE=1
export TESSDATA_PREFIX="$DIR/tesseract/share/tessdata"
exec "$DIR/python/bin/python3" -B "$DIR/raiopdf_ocr_progress.py" "$@"
EOF
  chmod 755 "$PAYLOAD_DIR/ocr/raiopdf-ocr-progress"

  generate_python_third_party_notice "$site_packages" "$PAYLOAD_DIR/ocr/THIRD-PARTY-PYTHON.md"
}

generate_python_third_party_notice() {
  local site_packages=$1 notice_file=$2
  "$HOST_PYTHON" - "$site_packages" "$notice_file" <<'PY'
from email import policy
from email.parser import BytesParser
from pathlib import Path
import re, sys

site_packages = Path(sys.argv[1])
notice_file = Path(sys.argv[2])
metadata_files = sorted(site_packages.glob("*.dist-info/METADATA"))
if not metadata_files:
    raise SystemExit(f"No Python wheel METADATA files found in {site_packages}")

def clean(value):
    value = value or "Not declared in METADATA"
    value = re.sub(r"\s+", " ", value).strip()
    return value.replace("\\", "\\\\").replace("|", "\\|")

def project_urls(metadata):
    urls = {}
    for item in metadata.get_all("Project-URL", []):
        label, sep, url = item.partition(",")
        if sep:
            urls[label.strip().lower()] = url.strip()
    return urls

def homepage(metadata):
    direct = metadata.get("Home-page")
    if direct:
        return direct
    urls = project_urls(metadata)
    for label in ("homepage","home","source","source code","repository","code","documentation"):
        if label in urls:
            return urls[label]
    return None

rows = []
for metadata_file in metadata_files:
    with metadata_file.open("rb") as handle:
        metadata = BytesParser(policy=policy.default).parse(handle)
    fallback_name = metadata_file.parent.name
    if fallback_name.endswith(".dist-info"):
        fallback_name = fallback_name[:-len(".dist-info")]
    name = metadata.get("Name") or fallback_name
    version = metadata.get("Version")
    license_value = metadata.get("License-Expression") or metadata.get("License")
    rows.append((name, version, license_value, homepage(metadata)))

rows.sort(key=lambda row: row[0].lower())
lines = [
    "# Python OCR Third-Party Notices",
    "",
    "Generated from installed wheel `*.dist-info/METADATA` files in the bundled OCRmyPDF Python environment.",
    "",
    "| Component | Version | License | Homepage |",
    "| --- | --- | --- | --- |",
]
for name, version, license_value, home in rows:
    lines.append(f"| {clean(name)} | {clean(version)} | {clean(license_value)} | {clean(home)} |")
notice_file.write_text("\n".join(lines) + "\n", encoding="utf-8")
PY
}

copy_engine_jar() {
  local dest="$PAYLOAD_DIR/engine/stirling.jar"
  local pinned_tag dist_jar
  pinned_tag=$(<"$REPO_ROOT/engine/PINNED_TAG")
  dist_jar="$REPO_ROOT/engine/dist/stirling-pdf-${pinned_tag#v}-${ENGINE_PLATFORM}.jar"

  # Reuse an already-verified engine JAR (matching tag/commit/platform/sha256)
  # to skip a costly re-vendor + gradle rebuild.
  if ! verify_engine_dist_jar "$dist_jar"; then
    bash "$REPO_ROOT/engine/vendor.sh"
    PLATFORM="$ENGINE_PLATFORM" bash "$REPO_ROOT/engine/build.sh"
  fi
  if ! verify_engine_dist_jar "$dist_jar"; then
    echo "Could not find a verified engine dist JAR for $ENGINE_PLATFORM." >&2
    exit 1
  fi
  mkdir -p -- "$(dirname -- "$dest")"
  cp -- "$dist_jar" "$dest"
}

verify_engine_dist_jar() {
  local dist_jar=$1 manifest="$1.source" expected_tag expected_commit actual_sha
  expected_tag=$(<"$REPO_ROOT/engine/PINNED_TAG")
  expected_commit=$(<"$REPO_ROOT/engine/PINNED_COMMIT")
  if [[ ! -f "$dist_jar" || ! -f "$manifest" ]]; then
    return 1
  fi
  actual_sha=$(sha256_file "$dist_jar")
  grep -Fx "tag=$expected_tag" "$manifest" >/dev/null &&
    grep -Fx "commit=$expected_commit" "$manifest" >/dev/null &&
    grep -Fx "platform=$ENGINE_PLATFORM" "$manifest" >/dev/null &&
    grep -Fx "sha256=$actual_sha" "$manifest" >/dev/null
}

# ---------------------------------------------------------------------------
# Relocatability pass: dereference symlinks (the boundary validator forbids
# them), strip Python bytecode caches, and normalise permissions.
# ---------------------------------------------------------------------------

# Remove Windows/macOS artifacts the Linux boundary forbids and runtime-
# unnecessary tooling from the bundled CPython. python-build-standalone ships a
# full stdlib (idlelib, venv scripts, pip's vendored Windows launchers) that
# carries .bat/.exe/.ps1/.ico files no Linux payload needs.
prune_payload() {
  echo "Pruning foreign artifacts and unused Python tooling..." >&2
  local py_lib="$PAYLOAD_DIR/ocr/python/lib/python$PYTHON_VERSION"
  rm -rf -- \
    "$py_lib/idlelib" \
    "$py_lib/turtledemo" \
    "$py_lib/test" \
    "$py_lib/ensurepip" \
    "$py_lib/venv/scripts" \
    2>/dev/null || true
  # pip is only needed at assembly time to install OCRmyPDF; drop it (and its
  # vendored Windows .exe launchers) from the shipped runtime.
  rm -rf -- "$py_lib"/site-packages/pip "$py_lib"/site-packages/pip-*.dist-info 2>/dev/null || true
  # Bundled terminfo database: only curses reads it and OCRmyPDF never does.
  # Its iTerm.app entries also trip the macOS-bundle boundary check.
  rm -rf -- "$PAYLOAD_DIR/ocr/python/share/terminfo" 2>/dev/null || true
  # Tcl/Tk GUI runtime: unused by OCRmyPDF.
  local py_root="$PAYLOAD_DIR/ocr/python/lib"
  rm -rf -- "$py_root"/tcl[0-9]* "$py_root"/tk[0-9]* "$py_root"/thread[0-9]* "$py_root"/itcl[0-9]* "$py_root"/tdbc[0-9]* 2>/dev/null || true
  rm -f -- "$py_root"/libtcl*.so* "$py_root"/libtk*.so* 2>/dev/null || true
  rm -f -- "$py_lib"/lib-dynload/_tkinter*.so 2>/dev/null || true
  # Any remaining foreign-extension files anywhere in the payload.
  find "$PAYLOAD_DIR" -type f \( \
    -name "*.bat" -o -name "*.cmd" -o -name "*.exe" -o -name "*.dll" \
    -o -name "*.msi" -o -name "*.ps1" -o -name "*.ico" \
    -o -name "*.dylib" -o -name "*.icns" \) -delete 2>/dev/null || true
}

make_relocatable() {
  prune_payload
  echo "Dereferencing symlinks under payload..." >&2
  # Resolve symlinks to real content (targets are internal to the payload:
  # JRE/Python ship internal symlinks). Iterate until none remain.
  local pass=0 remaining
  while :; do
    remaining=$(find "$PAYLOAD_DIR" -type l | wc -l | tr -d ' ')
    [[ "$remaining" == "0" ]] && break
    pass=$((pass + 1))
    if (( pass > 10 )); then
      echo "Too many symlink resolution passes; possible cycle." >&2
      find "$PAYLOAD_DIR" -type l >&2
      exit 1
    fi
    while IFS= read -r link; do
      [[ -z "$link" ]] && continue
      local target
      target=$(readlink -f -- "$link" 2>/dev/null) || target=""
      if [[ -z "$target" || ! -e "$target" ]]; then
        echo "Removing broken symlink: $link" >&2
        rm -f -- "$link"
        continue
      fi
      rm -f -- "$link"
      if [[ -d "$target" ]]; then
        cp -R "$target" "$link"
      else
        cp -- "$target" "$link"
      fi
    done < <(find "$PAYLOAD_DIR" -type l)
  done

  echo "Stripping Python bytecode caches..." >&2
  find "$PAYLOAD_DIR" -type d -name "__pycache__" -prune -exec rm -rf {} + 2>/dev/null || true
  find "$PAYLOAD_DIR" -type f -name "*.pyc" -delete 2>/dev/null || true

  # Make every payload file owner-writable and world-readable. The bundled JRE
  # ships read-only (0444) legal files; Tauri's resource walker opens resources
  # read-write and fails with EACCES on them. Installed packages are read by
  # every user, so nothing may be owner-only.
  chmod -R u+w,a+rX "$PAYLOAD_DIR" 2>/dev/null || true
}

generate_payload_manifest() {
  node "$SCRIPT_DIR/payload-manifest.mjs" --generate --platform linux-x64 --payload-dir "$PAYLOAD_DIR" \
    "${manifest_require_args[@]}"
}

verify_payload() {
  node "$REPO_ROOT/scripts/generate-legal-notices.mjs" --platform linux-x64 --payload-dir "$PAYLOAD_DIR" --check
  node "$SCRIPT_DIR/payload-manifest.mjs" --verify --platform linux-x64 --payload-dir "$PAYLOAD_DIR" \
    "${manifest_require_args[@]}"
  node "$REPO_ROOT/scripts/validate-package-boundary.mjs" --platform linux-x64 --root "$PAYLOAD_DIR"
  printf 'Payload assembled at %s\n' "$PAYLOAD_DIR"
  printf 'Payload size: %s\n' "$(du -sh "$PAYLOAD_DIR" | awk '{print $1}')"
}

# Build the --require argument list once for both generate and verify.
manifest_require_args=()
for required in "${REQUIRED_PAYLOAD_FILES[@]}"; do
  manifest_require_args+=(--require "$required")
done

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "x86_64" ]]; then
  echo "assemble-linux-x64 must run on a Linux x86_64 host (got $(uname -s) $(uname -m))." >&2
  exit 1
fi

if [[ "$MODE" == "verify" ]]; then
  HOST_PYTHON=$(find_host_python)
  need node
  verify_payload
  exit 0
fi

need curl
need node
need tar
need xz "xz-utils, for the Ghostscript and libpng source archives"
need cmake "build tool for qpdf/libjpeg-turbo"
need make
need gcc
need g++
need nasm "SIMD assembler for libjpeg-turbo"
need autoreconf "autoconf/automake for tesseract"
need libtoolize "libtool for tesseract"
need pkg-config "pkg-config for tesseract/leptonica"
need readelf "binutils, for the self-contained binary check"
need objdump "binutils, for the glibc symbol report"
HOST_PYTHON=$(find_host_python)

if [[ "$(sha256_file "$REQ_FILE")" != "$OCRMYPDF_REQUIREMENTS_SHA256" ]]; then
  echo "Checksum mismatch for $OCRMYPDF_REQUIREMENTS" >&2
  exit 1
fi

mkdir -p -- "$DOWNLOAD_DIR" "$WORK_DIR" "$PREFIX_ROOT"

# Build native OCR tools first (into the persistent cache prefixes) so a failure
# here surfaces before the payload dir is wiped.
build_ghostscript
build_qpdf
build_tesseract

rm -rf -- "$PAYLOAD_DIR"
mkdir -p -- "$PAYLOAD_DIR/ocr"
touch "$PAYLOAD_DIR/.gitkeep"

install_jre
copy_engine_jar
install_node_runtime
install_python_ocrmypdf
stage_native_ocr_tools
node "$SCRIPT_DIR/build-mcp-runtime.mjs" --platform linux-x64
node "$REPO_ROOT/scripts/generate-legal-notices.mjs" --platform linux-x64 --payload-dir "$PAYLOAD_DIR"
make_relocatable
rm -f -- "$PAYLOAD_DIR/.gitkeep"

generate_payload_manifest
verify_payload
