import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { verifyPayloadManifest, writePayloadManifest } from "./payload-manifest.mjs";

function fixture(files) {
  const root = mkdtempSync(path.join(os.tmpdir(), "raiopdf-payload-"));
  for (const [relative, contents] of Object.entries(files)) {
    const file = path.join(root, ...relative.split("/"));
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, contents);
  }
  return root;
}

test("manifest verifies exact files for the selected platform", (context) => {
  const root = fixture({ "engine/stirling.jar": "engine", "jre/bin/java": "runtime" });
  context.after(() => rmSync(root, { recursive: true, force: true }));
  writePayloadManifest(root);
  assert.deepEqual(verifyPayloadManifest(root, "macos-arm64", {
    requiredFiles: ["engine/stirling.jar", "jre/bin/java"],
  }).files, 2);
});

test("manifest rejects files from the other platform", (context) => {
  const root = fixture({ "engine/stirling.jar": "engine", "ocr/bin/helper.exe": "foreign" });
  context.after(() => rmSync(root, { recursive: true, force: true }));
  writePayloadManifest(root);
  assert.throws(() => verifyPayloadManifest(root, "macos-arm64"), /Foreign file/);
});

test("manifest rejects generated Python caches instead of hiding their size", (context) => {
  const root = fixture({ "ocr/python/__pycache__/module.pyc": "cache" });
  context.after(() => rmSync(root, { recursive: true, force: true }));
  writePayloadManifest(root);
  assert.throws(() => verifyPayloadManifest(root, "macos-arm64"), /Python cache/);
});

test("manifest detects unrecorded mutation", (context) => {
  const root = fixture({ "engine/stirling.jar": "before" });
  context.after(() => rmSync(root, { recursive: true, force: true }));
  writePayloadManifest(root);
  writeFileSync(path.join(root, "engine", "stirling.jar"), "after");
  assert.throws(() => verifyPayloadManifest(root, "macos-arm64"), /mismatch/i);
});

test("linux-x64 manifest verifies the Linux layout and rejects Windows and macOS files", (context) => {
  const linuxFiles = {
    "engine/stirling.jar": "engine",
    "jre/bin/java": "runtime",
    "ocr/qpdf/bin/qpdf": "qpdf",
    "ocr/python/lib/libpython3.13.so.1.0": "python",
  };
  const root = fixture(linuxFiles);
  context.after(() => rmSync(root, { recursive: true, force: true }));
  writePayloadManifest(root);
  assert.equal(
    verifyPayloadManifest(root, "linux-x64", { requiredFiles: Object.keys(linuxFiles) }).files,
    4,
  );

  for (const foreign of ["ocr/qpdf/bin/qpdf.exe", "ocr/ocrmypdf.cmd", "ocr/lib/libtesseract.dylib"]) {
    const dirty = fixture({ ...linuxFiles, [foreign]: "foreign" });
    context.after(() => rmSync(dirty, { recursive: true, force: true }));
    writePayloadManifest(dirty);
    assert.throws(() => verifyPayloadManifest(dirty, "linux-x64"), /Foreign file/, foreign);
  }
});

test("linux-x64 manifest requires every listed runtime file", (context) => {
  const root = fixture({ "engine/stirling.jar": "engine" });
  context.after(() => rmSync(root, { recursive: true, force: true }));
  writePayloadManifest(root);
  assert.throws(
    () => verifyPayloadManifest(root, "linux-x64", { requiredFiles: ["ocr/gs/bin/gs"] }),
    /Required payload file missing from manifest: ocr\/gs\/bin\/gs/,
  );
});
