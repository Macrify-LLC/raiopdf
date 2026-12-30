import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const generator = path.join(repoRoot, "scripts", "generate-legal-notices.mjs");

function readPin(pinsFile, key) {
  const contents = readFileSync(path.join(repoRoot, "installer", pinsFile), "utf8");
  const match = new RegExp(`^${key}=(.*)$`, "mu").exec(contents);
  if (!match) {
    throw new Error(`${key} not found in ${pinsFile}`);
  }
  return match[1].trim();
}

function runGenerator(payloadDir, platform, pinsFile) {
  return spawnSync(
    process.execPath,
    [
      generator,
      "--platform",
      platform,
      "--pins",
      path.join(repoRoot, "installer", pinsFile),
      "--payload-dir",
      payloadDir,
    ],
    { cwd: repoRoot, encoding: "utf8" },
  );
}

test("Windows legal payload records the explicit Windows pins and platform", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-windows-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "windows-x64", "PINS.windows-x64.env");
  assert.equal(result.status, 0, result.stderr);
  const manifest = JSON.parse(
    readFileSync(path.join(payloadDir, "legal", "COMPONENT-MANIFEST.json"), "utf8"),
  );
  assert.equal(manifest.provenancePins, "installer/PINS.windows-x64.env");
  assert.deepEqual(
    manifest.platforms.map(({ id, status }) => ({ id, status })),
    [{ id: "windows-x64", status: "shipping" }],
  );
});

test("Mac legal generation fails before writing when native pins are incomplete", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-mac-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  // installer/PINS.macos-arm64.env is complete (macOS is a supported
  // platform now), so exercise the incomplete-provenance gate with a
  // deliberately truncated pins file instead — missing every
  // macOS-only source-build pin (PYTHON_STANDALONE_*, TESSERACT_SOURCE_*,
  // LEPTONICA_*, ...).
  const incompletePinsPath = path.join(payloadDir, "incomplete-macos-arm64.env");
  writeFileSync(
    incompletePinsPath,
    [
      "TEMURIN_JRE_VERSION=25.0.3+9",
      "TEMURIN_JRE_URL=https://example.invalid/jre.tar.gz",
      "TEMURIN_JRE_SHA256=0000000000000000000000000000000000000000000000000000000000000",
    ].join("\n"),
    "utf8",
  );

  const result = spawnSync(
    process.execPath,
    [generator, "--platform", "macos-arm64", "--pins", incompletePinsPath, "--payload-dir", payloadDir],
    { cwd: repoRoot, encoding: "utf8" },
  );
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /macos-arm64 legal provenance is incomplete/);
  assert.match(result.stderr, /PYTHON_STANDALONE_VERSION/);
  assert.equal(existsSync(path.join(payloadDir, "legal")), false);
});

test("macOS PINS file in the repo is complete (real-pins regression guard)", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-mac-complete-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "macos-arm64", "PINS.macos-arm64.env");
  assert.equal(result.status, 0, result.stderr);
});

test("Mac selection refuses Windows pins rather than emitting Windows claims", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-cross-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "macos-arm64", "PINS.windows-x64.env");
  assert.notEqual(result.status, 0);
  // The Windows pins file has none of the macOS source-build pins
  // (PYTHON_STANDALONE_*, TESSERACT_SOURCE_*, LEPTONICA_*, ...), so mac
  // selection fails the same incomplete-provenance gate as an empty file
  // rather than silently emitting Windows binary claims under a mac label.
  assert.match(result.stderr, /macos-arm64 legal provenance is incomplete/);
  assert.match(result.stderr, /PYTHON_STANDALONE_VERSION/);
  assert.equal(existsSync(path.join(payloadDir, "legal")), false);
});

test("Windows legal payload keeps the byte-identical Ghostscript alias narrative", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-windows-gs-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "windows-x64", "PINS.windows-x64.env");
  assert.equal(result.status, 0, result.stderr);

  const manifest = JSON.parse(
    readFileSync(path.join(payloadDir, "legal", "COMPONENT-MANIFEST.json"), "utf8"),
  );
  const ghostscript = manifest.components.find((entry) => entry.name === "Ghostscript");
  assert.equal(ghostscript.license, "AGPL-3.0-only");
  assert.deepEqual(ghostscript.binary.payloadPaths, ["ocr/gs/bin/gswin64c.exe", "ocr/gs/bin/gs.exe"]);
  assert.match(ghostscript.modificationStatus, /Unmodified upstream Windows x64 installer payload/);

  const notices = readFileSync(path.join(payloadDir, "legal", "THIRD-PARTY-NOTICES.txt"), "utf8");
  assert.match(notices, /byte-identical convenience alias/);
  // The macOS-only image-library attribution section must never leak into the
  // Windows notices (Windows output is byte-frozen).
  assert.doesNotMatch(notices, /Statically Linked Image Libraries/);
});

test("macOS legal payload records the source-built pins and platform", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-macos-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "macos-arm64", "PINS.macos-arm64.env");
  assert.equal(result.status, 0, result.stderr);

  const manifest = JSON.parse(
    readFileSync(path.join(payloadDir, "legal", "COMPONENT-MANIFEST.json"), "utf8"),
  );
  assert.equal(manifest.provenancePins, "installer/PINS.macos-arm64.env");
  assert.deepEqual(
    manifest.platforms.map(({ id, status, enginePlatform }) => ({ id, status, enginePlatform })),
    [{ id: "macos-arm64", status: "shipping", enginePlatform: "darwin-arm64" }],
  );

  const ghostscript = manifest.components.find((entry) => entry.name === "Ghostscript");
  assert.equal(ghostscript.license, "AGPL-3.0-only");
  assert.equal(ghostscript.binary, undefined);
  assert.equal(ghostscript.source.url, readPin("PINS.macos-arm64.env", "GHOSTSCRIPT_SOURCE_URL"));
  assert.equal(ghostscript.source.sha256, readPin("PINS.macos-arm64.env", "GHOSTSCRIPT_SOURCE_SHA256"));
  assert.deepEqual(ghostscript.payloadPaths, ["ocr/gs/bin/gs"]);
  assert.doesNotMatch(ghostscript.modificationStatus, /Unmodified upstream Windows/);
  assert.match(ghostscript.modificationStatus, /Built from the pinned upstream/);

  const tesseract = manifest.components.find((entry) => entry.name === "Tesseract OCR");
  assert.deepEqual(tesseract.payloadPaths, ["ocr/tesseract/bin/tesseract"]);
  assert.equal(tesseract.binary, undefined);

  const qpdf = manifest.components.find((entry) => entry.name === "qpdf");
  assert.deepEqual(qpdf.payloadPaths, ["ocr/qpdf/bin/qpdf"]);

  const python = manifest.components.find((entry) => entry.name === "Python (python-build-standalone)");
  assert.ok(python, "expected a python-build-standalone component on macOS");
  assert.deepEqual(python.payloadPaths, ["ocr/python/bin/python3"]);

  // SPDX expressions verified against the license files shipped in the exact
  // pinned source tarballs (leptonica-license.txt, libpng LICENSE, libtiff
  // LICENSE.md, libjpeg-turbo LICENSE.md + README.ijg). libjpeg-turbo's
  // BSD-3-Clause portions (TurboJPEG API, build system) are not linked, so
  // only IJG AND Zlib apply to the shipped binaries.
  const imageLibraryLicenses = {
    Leptonica: "Leptonica",
    libpng: "libpng-2.0",
    libtiff: "libtiff",
    "libjpeg-turbo": "IJG AND Zlib",
  };
  for (const [name, license] of Object.entries(imageLibraryLicenses)) {
    const entry = manifest.components.find((candidate) => candidate.name === name);
    assert.ok(entry, `expected ${name} in the macOS component manifest`);
    assert.equal(entry.license, license, `expected verified SPDX expression for ${name}`);
  }

  const notices = readFileSync(path.join(payloadDir, "legal", "THIRD-PARTY-NOTICES.txt"), "utf8");
  assert.doesNotMatch(notices, /gswin64c\.exe/);
  assert.match(notices, /built from the pinned upstream AGPL-3\.0 source archive/i);
  // IJG license clause 2: binary distributions must carry this statement.
  assert.match(notices, /This software is based in part on the work of the Independent JPEG Group\./);

  const correspondence = readFileSync(
    path.join(payloadDir, "legal", "RELEASE-SOURCE-CORRESPONDENCE.md"),
    "utf8",
  );
  assert.doesNotMatch(correspondence, /gswin64c\.exe/);

  const sourceOffer = readFileSync(
    path.join(payloadDir, "legal", "source-offers", "GHOSTSCRIPT-SOURCE-OFFER.txt"),
    "utf8",
  );
  assert.doesNotMatch(sourceOffer, /gswin64c\.exe/);
});

test("macOS legal payload check passes against a matching fake payload", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-macos-check-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const generateResult = runGenerator(payloadDir, "macos-arm64", "PINS.macos-arm64.env");
  assert.equal(generateResult.status, 0, generateResult.stderr);

  const checkResult = spawnSync(
    process.execPath,
    [
      generator,
      "--platform",
      "macos-arm64",
      "--pins",
      path.join(repoRoot, "installer", "PINS.macos-arm64.env"),
      "--payload-dir",
      payloadDir,
      "--check",
    ],
    { cwd: repoRoot, encoding: "utf8" },
  );
  assert.equal(checkResult.status, 0, checkResult.stderr);
});

test("Linux legal payload records the source-built pins and platform", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-linux-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "linux-x64", "PINS.linux-x64.env");
  assert.equal(result.status, 0, result.stderr);

  const manifest = JSON.parse(
    readFileSync(path.join(payloadDir, "legal", "COMPONENT-MANIFEST.json"), "utf8"),
  );
  assert.equal(manifest.provenancePins, "installer/PINS.linux-x64.env");
  assert.deepEqual(
    manifest.platforms.map(({ id, status, enginePlatform }) => ({ id, status, enginePlatform })),
    [{ id: "linux-x64", status: "shipping", enginePlatform: "linux-x64" }],
  );

  const ghostscript = manifest.components.find((entry) => entry.name === "Ghostscript");
  assert.equal(ghostscript.license, "AGPL-3.0-only");
  assert.equal(ghostscript.binary, undefined);
  assert.equal(ghostscript.source.url, readPin("PINS.linux-x64.env", "GHOSTSCRIPT_SOURCE_URL"));
  assert.equal(ghostscript.source.sha256, readPin("PINS.linux-x64.env", "GHOSTSCRIPT_SOURCE_SHA256"));
  assert.deepEqual(ghostscript.payloadPaths, ["ocr/gs/bin/gs"]);
  assert.match(ghostscript.modificationStatus, /self-contained x86_64 binary/);
  assert.doesNotMatch(ghostscript.modificationStatus, /arm64/);
  // The Linux build swaps three library folders and patches OpenJPEG.
  assert.doesNotMatch(ghostscript.modificationStatus, /makes no functional modifications/);
  assert.deepEqual(
    ghostscript.replacedBundledLibraries.map(({ name, folder, version, sha256 }) => ({ name, folder, version, sha256 })),
    [
      ["zlib", "zlib", "ZLIB"],
      ["libpng", "libpng", "LIBPNG"],
      ["libtiff", "tiff", "LIBTIFF"],
    ].map(([name, folder, pin]) => ({
      name,
      folder,
      version: readPin("PINS.linux-x64.env", `${pin}_VERSION`),
      sha256: readPin("PINS.linux-x64.env", `${pin}_SOURCE_SHA256`),
    })),
  );
  assert.deepEqual(
    ghostscript.patches.map(({ file, url, sha256 }) => ({ file, url, sha256 })),
    [1, 2].map((number) => ({
      file: `installer/ghostscript-patches/${readPin("PINS.linux-x64.env", `GHOSTSCRIPT_OPENJPEG_PATCH_${number}`)}`,
      url: readPin("PINS.linux-x64.env", `GHOSTSCRIPT_OPENJPEG_PATCH_${number}_URL`),
      sha256: readPin("PINS.linux-x64.env", `GHOSTSCRIPT_OPENJPEG_PATCH_${number}_SHA256`),
    })),
  );
  for (const patch of ghostscript.patches) {
    assert.ok(existsSync(path.join(repoRoot, ...patch.file.split("/"))), patch.file);
  }

  const python = manifest.components.find((entry) => entry.name === "Python (python-build-standalone)");
  assert.equal(python.binary.url, readPin("PINS.linux-x64.env", "PYTHON_STANDALONE_URL"));
  assert.match(python.binary.url, /x86_64-unknown-linux-gnu-install_only\.tar\.gz$/);

  const canvas = manifest.components.find((entry) => entry.name === "@napi-rs/canvas");
  assert.ok(
    canvas.payloadPaths.includes("mcp/node_modules/@napi-rs/canvas-linux-x64-gnu/package.json"),
  );

  const zlib = manifest.components.find((entry) => entry.name === "zlib");
  assert.equal(zlib.license, "Zlib");
  assert.equal(zlib.source.sha256, readPin("PINS.linux-x64.env", "ZLIB_SOURCE_SHA256"));
  for (const name of ["Leptonica", "libpng", "libtiff", "libjpeg-turbo"]) {
    assert.ok(manifest.components.some((entry) => entry.name === name), `expected ${name}`);
  }

  const files = ["THIRD-PARTY-NOTICES.txt", "RELEASE-SOURCE-CORRESPONDENCE.md", "source-offers/GHOSTSCRIPT-SOURCE-OFFER.txt"];
  for (const file of files) {
    const text = readFileSync(path.join(payloadDir, "legal", ...file.split("/")), "utf8");
    assert.doesNotMatch(text, /gswin64c\.exe|macOS|arm64/, file);
    // Each Ghostscript notice names the swapped libraries and patches.
    assert.doesNotMatch(text, /no functional (source )?modifications/, file);
    for (const pin of [
      "ZLIB_SOURCE_SHA256",
      "LIBPNG_SOURCE_SHA256",
      "LIBTIFF_SOURCE_SHA256",
      "GHOSTSCRIPT_OPENJPEG_PATCH_1_URL",
      "GHOSTSCRIPT_OPENJPEG_PATCH_1_SHA256",
      "GHOSTSCRIPT_OPENJPEG_PATCH_2_URL",
      "GHOSTSCRIPT_OPENJPEG_PATCH_2_SHA256",
    ]) {
      assert.ok(text.includes(readPin("PINS.linux-x64.env", pin)), `${file} lacks ${pin}`);
    }
  }
  const notices = readFileSync(path.join(payloadDir, "legal", "THIRD-PARTY-NOTICES.txt"), "utf8");
  assert.match(notices, /This software is based in part on the work of the Independent JPEG Group\./);

  const checkResult = spawnSync(
    process.execPath,
    [
      generator,
      "--platform",
      "linux-x64",
      "--pins",
      path.join(repoRoot, "installer", "PINS.linux-x64.env"),
      "--payload-dir",
      payloadDir,
      "--check",
    ],
    { cwd: repoRoot, encoding: "utf8" },
  );
  assert.equal(checkResult.status, 0, checkResult.stderr);
});

test("Linux legal generation refuses the macOS pins", (context) => {
  const payloadDir = mkdtempSync(path.join(os.tmpdir(), "raiopdf-legal-linux-pins-"));
  context.after(() => rmSync(payloadDir, { recursive: true, force: true }));

  const result = runGenerator(payloadDir, "linux-x64", "PINS.macos-arm64.env");
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /linux-x64 legal provenance is incomplete/);
  assert.equal(existsSync(path.join(payloadDir, "legal", "COMPONENT-MANIFEST.json")), false);
});
