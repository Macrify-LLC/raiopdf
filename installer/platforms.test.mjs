import assert from "node:assert/strict";
import test from "node:test";

import {
  PLATFORM_IDS,
  assertOutsideForeignPlatformRoots,
  canonicalArtifactNames,
  getHostPlatformId,
  getPlatform,
  platformPath,
} from "./platforms.mjs";

test("descriptors expose distinct package and updater identities", () => {
  assert.deepEqual(PLATFORM_IDS, ["windows-x64", "macos-arm64", "linux-x64"]);

  const windows = getPlatform("windows-x64");
  assert.equal(windows.rustTarget, "x86_64-pc-windows-msvc");
  assert.equal(windows.updaterPlatform, "windows-x86_64");
  assert.equal(windows.pinsFile, "installer/PINS.windows-x64.env");
  assert.equal(windows.paths.payloadOutputDir.endsWith("/windows-x64"), true);
  assert.deepEqual(windows.nativeBinaryExceptions, [
    { path: "ocr/gs/vcredist_x64.exe", format: "pe", architecture: "x86" },
  ]);

  const macos = getPlatform("macos-arm64");
  assert.equal(macos.rustTarget, "aarch64-apple-darwin");
  assert.equal(macos.updaterPlatform, "darwin-aarch64");
  assert.equal(macos.pinsFile, "installer/PINS.macos-arm64.env");
  assert.equal(macos.paths.payloadOutputDir.endsWith("/macos-arm64"), true);
  assert.deepEqual(macos.nativeBinaryExceptions, []);
  assert.notEqual(windows.paths.payloadCacheDir, macos.paths.payloadCacheDir);
  assert.notEqual(windows.paths.releaseStageDir, macos.paths.releaseStageDir);

  const linux = getPlatform("linux-x64");
  assert.equal(linux.enginePlatform, "linux-x64");
  assert.equal(linux.rustTarget, "x86_64-unknown-linux-gnu");
  assert.equal(linux.updaterPlatform, "linux-x86_64");
  assert.equal(linux.nodePlatform, "linux-x64");
  assert.equal(linux.assembler, "assemble-linux-x64.sh");
  assert.equal(linux.pinsFile, "installer/PINS.linux-x64.env");
  assert.equal(linux.paths.payloadOutputDir, "apps/shell/src-tauri/payload/linux-x64");
  assert.equal(linux.paths.payloadCacheDir, "installer/.payload-cache/linux-x64");
  assert.deepEqual(linux.nativeBinaryExceptions, []);
  for (const other of [windows, macos]) {
    assert.notEqual(linux.paths.payloadOutputDir, other.paths.payloadOutputDir);
    assert.notEqual(linux.paths.payloadCacheDir, other.paths.payloadCacheDir);
    assert.notEqual(linux.paths.releaseStageDir, other.paths.releaseStageDir);
    assert.notEqual(linux.pinsFile, other.pinsFile);
  }
});

test("artifact names and patterns are platform-specific", () => {
  const windows = canonicalArtifactNames("windows-x64", "1.2.3");
  assert.deepEqual(windows, {
    installer: "RaioPDF-1.2.3-windows-x64-setup.exe",
    updater: "RaioPDF-1.2.3-windows-x64-setup.exe",
  });
  assert.match(windows.installer, getPlatform("windows-x64").artifact.installerPattern);
  assert.match("RaioPDF_1.2.3_x64-setup.exe", getPlatform("windows-x64").artifact.rawInstallerPattern);

  const macos = canonicalArtifactNames("macos-arm64", "1.2.3-beta.1");
  assert.deepEqual(macos, {
    installer: "RaioPDF-1.2.3-beta.1-macos-arm64.dmg",
    updater: "RaioPDF-1.2.3-beta.1-macos-arm64.app.tar.gz",
  });
  assert.match(macos.installer, getPlatform("macos-arm64").artifact.installerPattern);
  assert.match("RaioPDF_1.2.3_aarch64.dmg", getPlatform("macos-arm64").artifact.rawInstallerPattern);
  assert.match(macos.updater, getPlatform("macos-arm64").artifact.updaterPattern);

  const linux = canonicalArtifactNames("linux-x64", "1.2.3");
  assert.deepEqual(linux, {
    installer: "RaioPDF-1.2.3-linux-x64.AppImage",
    updater: "RaioPDF-1.2.3-linux-x64.AppImage",
    package: "RaioPDF-1.2.3-linux-x64.deb",
  });
  const linuxArtifact = getPlatform("linux-x64").artifact;
  assert.match(linux.installer, linuxArtifact.installerPattern);
  assert.match(linux.updater, linuxArtifact.updaterPattern);
  assert.match(linux.package, linuxArtifact.packagePattern);
  // Tauri's raw Linux bundle names use the Debian architecture name.
  assert.match("RaioPDF_1.2.3_amd64.AppImage", linuxArtifact.rawInstallerPattern);
  assert.match("RaioPDF_1.2.3_amd64.deb", linuxArtifact.rawPackagePattern);
  assert.doesNotMatch("RaioPDF_1.2.3_arm64.deb", linuxArtifact.rawPackagePattern);
  assert.doesNotMatch("RaioPDF-1.2.3-linux-x64.deb", linuxArtifact.installerPattern);
});

test("foreign file markers reject cross-platform payload leakage", () => {
  const windowsMarkers = getPlatform("windows-x64").foreignFileMarkers;
  assert.equal(windowsMarkers.some((pattern) => pattern.test("payload/bin/helper.dylib")), true);
  assert.equal(windowsMarkers.some((pattern) => pattern.test("payload/ocr/qpdf/bin/qpdf.exe")), false);

  const macMarkers = getPlatform("macos-arm64").foreignFileMarkers;
  assert.equal(macMarkers.some((pattern) => pattern.test("payload/ocr/ocrmypdf.cmd")), true);
  assert.equal(macMarkers.some((pattern) => pattern.test("payload/lib/libqpdf.dylib")), false);
  assert.equal(macMarkers.some((pattern) => pattern.test("payload/linux-x64/ocr/gs")), true);
  assert.equal(windowsMarkers.some((pattern) => pattern.test("payload/linux-x64/ocr/gs")), true);

  const linuxMarkers = getPlatform("linux-x64").foreignFileMarkers;
  for (const foreign of [
    "payload/ocr/ocrmypdf.cmd",
    "payload/ocr/qpdf/bin/qpdf.exe",
    "payload/ocr/gs/bin/gsdll64.dll",
    "payload/lib/libqpdf.dylib",
    "payload/RaioPDF.app/Contents/Info.plist",
    "payload/icons/icon.icns",
    "payload/macos-arm64/jre/bin/java",
    "payload/mcp/node_modules/win32-x64/x.node",
    "RaioPDF_1.2.3_x64-setup.nsis.zip",
  ]) {
    assert.equal(linuxMarkers.some((pattern) => pattern.test(foreign)), true, foreign);
  }
  for (const native of [
    "payload/ocr/qpdf/bin/qpdf",
    "payload/ocr/python/lib/libpython3.13.so.1.0",
    "payload/mcp/node_modules/@napi-rs/canvas-linux-x64-gnu/skia.linux-x64-gnu.node",
  ]) {
    assert.equal(linuxMarkers.some((pattern) => pattern.test(native)), false, native);
  }
});

test("host and path resolution remain explicit", () => {
  assert.equal(getHostPlatformId({ platform: "win32", arch: "x64" }), "windows-x64");
  assert.equal(getHostPlatformId({ platform: "darwin", arch: "arm64" }), "macos-arm64");
  assert.equal(getHostPlatformId({ platform: "linux", arch: "x64" }), "linux-x64");
  assert.throws(() => getHostPlatformId({ platform: "darwin", arch: "x64" }), /Unsupported/);
  assert.throws(() => getHostPlatformId({ platform: "linux", arch: "arm64" }), /Unsupported/);
  assert.match(platformPath("C:/repo", "windows-x64", "payloadOutputDir"), /windows-x64$/);
  // PlatformPath resolves with the host's native separator.
  assert.match(platformPath("/repo", "linux-x64", "payloadOutputDir"), /payload[\\/]linux-x64$/);
  assert.throws(() => getPlatform("linux-arm64"), /Unsupported RaioPDF platform/);
  assert.throws(
    () =>
      assertOutsideForeignPlatformRoots(
        "C:/repo",
        "windows-x64",
        "payloadOutputDir",
        "C:/repo/apps/shell/src-tauri/payload/macos-arm64/nested",
      ),
    /enters the macos-arm64 namespace/,
  );
  assert.throws(
    () =>
      assertOutsideForeignPlatformRoots(
        "C:/repo",
        "macos-arm64",
        "pinsFile",
        "C:/repo/installer/PINS.windows-x64.env",
      ),
    /enters the windows-x64 namespace/,
  );
  assert.doesNotThrow(() =>
    assertOutsideForeignPlatformRoots(
      "C:/repo",
      "macos-arm64",
      "payloadOutputDir",
      "D:/temporary/raiopdf-macos-arm64",
    ),
  );
  assert.throws(
    () =>
      assertOutsideForeignPlatformRoots(
        "/repo",
        "linux-x64",
        "payloadCacheDir",
        "/repo/installer/.payload-cache/macos-arm64/downloads",
      ),
    /enters the macos-arm64 namespace/,
  );
  assert.throws(
    () =>
      assertOutsideForeignPlatformRoots(
        "/repo",
        "macos-arm64",
        "payloadOutputDir",
        "/repo/apps/shell/src-tauri/payload/linux-x64",
      ),
    /enters the linux-x64 namespace/,
  );
  assert.doesNotThrow(() =>
    assertOutsideForeignPlatformRoots(
      "/repo",
      "linux-x64",
      "pinsFile",
      "/repo/installer/PINS.linux-x64.env",
    ),
  );
});
