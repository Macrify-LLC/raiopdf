#!/usr/bin/env node
// Smoke an INSTALLED Linux .deb the way a user runs it.
//
// The Linux counterpart of scripts/smoke-packaged-app.mjs. It runs after
// `apt install ./RaioPDF_<version>_amd64.deb` and checks the installed tree,
// not the build tree:
//
//   1. layout: dpkg's file list holds the engine-host, the payload and a
//      .desktop entry whose Exec points at an installed binary.
//   2. engine: the installed engine-host boots with every RAIOPDF_ENGINE_* hint
//      stripped and a plain system PATH, announces a loopback port, reports
//      healthy, and /local/ocr and /local/pdfa return real PDFs. Passing means
//      the installed binaries found their own payload and used its tools.
//   3. ocrmypdf: the bundled ocrmypdf launcher OCRs an image-only PDF (a page
//      rendered to pixels by the bundled Ghostscript, wrapped by the bundled
//      img2pdf) and the output carries a text layer the input did not have.
//   4. gui (with --gui): the .desktop Exec binary starts and stays up. Run the
//      whole script under xvfb-run for this step.
//
// Usage:
//   node scripts/smoke-packaged-linux.mjs --deb path/to/RaioPDF_x_amd64.deb [--gui]
//   node scripts/smoke-packaged-linux.mjs --package <dpkg package name> [--gui]
//
// Exit code is non-zero when any check fails. The engine-host's stderr is teed
// to RAIOPDF_SMOKE_STDERR_LOG (default: $TMPDIR/engine-host.stderr.log).

import { execFileSync, spawn } from "node:child_process";
import {
  accessSync,
  constants,
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const fixture = path.join(repoRoot, "apps/mcp/eval/fixtures/five-pages.pdf");
const BOOT_TIMEOUT_MS = 120_000;
const CALL_TIMEOUT_MS = 300_000;
const GUI_SETTLE_MS = 20_000;
/** A plain system PATH: no developer shell, no Homebrew, no /usr/local. */
const SYSTEM_PATH = "/usr/bin:/bin";

function fail(message) {
  console.error(`FAIL  ${message}`);
  process.exitCode = 1;
}

function ok(message) {
  console.log(`ok    ${message}`);
}

function info(message) {
  console.log(`info  ${message}`);
}

function parseArgs(argv) {
  const args = { deb: null, pkg: null, gui: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--deb") args.deb = argv[++i];
    else if (arg === "--package") args.pkg = argv[++i];
    else if (arg === "--gui") args.gui = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  if (!args.deb && !args.pkg) throw new Error("pass --deb <file> or --package <name>");
  return args;
}

function packageName({ deb, pkg }) {
  if (pkg) return pkg;
  return execFileSync("dpkg-deb", ["-f", path.resolve(deb), "Package"], { encoding: "utf8" }).trim();
}

/** Every path dpkg recorded for the installed package. */
function installedFiles(pkg) {
  return execFileSync("dpkg", ["-L", pkg], { encoding: "utf8" })
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.startsWith("/"));
}

function isExecutableFile(file) {
  try {
    if (!statSync(file).isFile()) return false;
    accessSync(file, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

function locateLayout(files) {
  const engineHost = files.find(
    (file) => path.basename(file) === "raiopdf-engine-host" && isExecutableFile(file),
  );
  const launcher = files.find((file) => file.endsWith("/payload/ocr/ocrmypdf"));
  const payloadDir = launcher ? launcher.slice(0, -"/ocr/ocrmypdf".length) : null;
  const desktop = files.find(
    (file) => file.startsWith("/usr/share/applications/") && file.endsWith(".desktop"),
  );
  let mainBinary = null;
  if (desktop && existsSync(desktop)) {
    const exec = readFileSync(desktop, "utf8")
      .split("\n")
      .find((line) => line.startsWith("Exec="));
    if (exec) {
      // Exec=raiopdf-shell %U, or an absolute path. Field codes are dropped.
      const command = exec.slice("Exec=".length).trim().split(/\s+/)[0].replace(/^"|"$/g, "");
      mainBinary = command.startsWith("/")
        ? command
        : files.find((file) => path.basename(file) === command && isExecutableFile(file)) ?? null;
    }
  }
  return { engineHost, payloadDir, desktop, mainBinary };
}

/** An environment with every hint that could mask a broken install removed. */
function cleanEnv(extra = {}) {
  const stripped = new Set(["TESSDATA_PREFIX", "PYTHONHOME", "PYTHONPATH", "GS_LIB", "JAVA_HOME"]);
  const env = Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => !key.startsWith("RAIOPDF_ENGINE_") && !stripped.has(key),
    ),
  );
  env.PATH = SYSTEM_PATH;
  return { ...env, ...extra };
}

function stderrLogPath() {
  if (process.env.RAIOPDF_SMOKE_STDERR_LOG) return path.resolve(process.env.RAIOPDF_SMOKE_STDERR_LOG);
  return path.join(os.tmpdir(), "engine-host.stderr.log");
}

function teeStderr(child, logPath) {
  mkdirSync(path.dirname(logPath), { recursive: true });
  const stream = createWriteStream(logPath);
  let tail = "";
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk) => {
    stream.write(chunk);
    tail = (tail + chunk).slice(-4000);
  });
  return { logPath, tail: () => tail, close: () => new Promise((resolve) => stream.end(resolve)) };
}

function announcement(child) {
  return new Promise((resolve, reject) => {
    let buffered = "";
    const timer = setTimeout(
      () => reject(new Error(`engine-host never announced a port within ${BOOT_TIMEOUT_MS}ms`)),
      BOOT_TIMEOUT_MS,
    );
    const settle = (error, value) => {
      clearTimeout(timer);
      error ? reject(error) : resolve(value);
    };
    child.stdout.on("data", (chunk) => {
      buffered += chunk;
      const line = buffered.split("\n").find((candidate) => candidate.trim().startsWith("{"));
      if (!line) return;
      let parsed;
      try {
        parsed = JSON.parse(line);
      } catch {
        return;
      }
      if (parsed.error) settle(new Error(`engine-host refused to boot: ${parsed.error}`));
      else if (parsed.port && parsed.token) settle(null, parsed);
    });
    child.on("exit", (code) => settle(new Error(`engine-host exited early (code ${code})`)));
  });
}

async function post(endpoint, { port, token }, body, headers = {}) {
  const response = await fetch(`http://localhost:${port}${endpoint}`, {
    method: "POST",
    headers: {
      "X-RaioPDF-Auth": token,
      Origin: "http://localhost:4180",
      "Content-Type": "application/pdf",
      ...headers,
    },
    body,
    signal: AbortSignal.timeout(CALL_TIMEOUT_MS),
  });
  return { status: response.status, bytes: Buffer.from(await response.arrayBuffer()) };
}

async function smokeEngine(engineHost) {
  const pdf = readFileSync(fixture);
  // stdin stays piped: the host treats EOF as a shutdown signal.
  const child = spawn(engineHost, [], { env: cleanEnv(), stdio: ["pipe", "pipe", "pipe"] });
  const stderr = teeStderr(child, stderrLogPath());
  info(`engine-host stderr -> ${stderr.logPath}`);
  try {
    const engine = await announcement(child).catch((error) => {
      throw new Error(`${error.message}\n--- engine-host stderr (tail) ---\n${stderr.tail()}`);
    });
    if (!["127.0.0.1", "localhost", undefined].includes(engine.host)) {
      fail(`engine-host announced a non-loopback host: ${engine.host}`);
    }
    ok(`installed engine-host booted and found its payload (port ${engine.port})`);

    const status = await fetch(`http://localhost:${engine.port}/api/v1/info/status`, {
      headers: { "X-RaioPDF-Auth": engine.token, Origin: "http://localhost:4180" },
      signal: AbortSignal.timeout(60_000),
    });
    status.ok ? ok("bundled engine reports healthy") : fail(`engine status HTTP ${status.status}`);

    const ocr = await post("/local/ocr", engine, pdf);
    if (ocr.status === 200 && ocr.bytes.subarray(0, 4).toString() === "%PDF") {
      ok(`/local/ocr returned a PDF (${ocr.bytes.length} bytes)`);
    } else {
      fail(`/local/ocr HTTP ${ocr.status}: ${ocr.bytes.subarray(0, 160)}`);
    }

    const pdfa = await post("/local/pdfa", engine, pdf, { "X-RaioPDF-PdfA-Level": "2" });
    const marked = /pdfaid|OutputIntent/.test(pdfa.bytes.toString("latin1"));
    if (pdfa.status === 200 && marked) {
      ok(`/local/pdfa returned a real PDF/A (${pdfa.bytes.length} bytes)`);
    } else {
      fail(`/local/pdfa HTTP ${pdfa.status}${marked ? "" : " (no PDF/A markers)"}: ${pdfa.bytes.subarray(0, 160)}`);
    }
  } finally {
    child.stdin.end();
    child.kill();
    await stderr.close();
  }
}

function run(file, args, options = {}) {
  return execFileSync(file, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], ...options });
}

function smokeOcrmypdf(payloadDir) {
  const ocrDir = path.join(payloadDir, "ocr");
  const python = path.join(ocrDir, "python/bin/python3");
  const gs = path.join(ocrDir, "gs/bin/gs");
  const work = mkdtempSync(path.join(os.tmpdir(), "raiopdf-ocr-smoke-"));
  // Only the bundled tool dirs and the base system: a host tesseract or gs
  // cannot stand in for a missing bundled one.
  const toolPath = [
    path.join(ocrDir, "tesseract/bin"),
    path.join(ocrDir, "gs/bin"),
    path.join(ocrDir, "qpdf/bin"),
    SYSTEM_PATH,
  ].join(":");
  const env = cleanEnv({ PATH: toolPath, TMPDIR: work });
  // page: optional zero-based page index; all pages when omitted.
  const extractText = (pdfFile, page) =>
    run(python, ["-I", "-B", "-c",
      "import sys\nfrom pdfminer.high_level import extract_text\npages = [int(sys.argv[2])] if len(sys.argv) > 2 else None\nprint(extract_text(sys.argv[1], page_numbers=pages))",
      pdfFile, ...(page === undefined ? [] : [String(page)])], { env }).trim();
  try {
    const png = path.join(work, "page.png");
    run(gs, ["-q", "-dNOPAUSE", "-dBATCH", "-dSAFER", "-sDEVICE=png16m", "-r300",
      "-dFirstPage=1", "-dLastPage=1", `-sOutputFile=${png}`, fixture], { env });
    ok("bundled Ghostscript rendered a page to pixels");

    const imageOnly = path.join(work, "image-only.pdf");
    run(python, ["-I", "-B", "-c",
      "import sys, img2pdf\nopen(sys.argv[2], 'wb').write(img2pdf.convert(sys.argv[1]))",
      png, imageOnly], { env });
    const before = extractText(imageOnly);
    if (before.length > 0) {
      fail(`image-only fixture unexpectedly has a text layer (${before.length} chars)`);
      return;
    }
    ok("built an image-only PDF with no text layer");

    const out = path.join(work, "ocr.pdf");
    run(path.join(ocrDir, "ocrmypdf"), ["--output-type", "pdfa", imageOnly, out], { env });
    // Page 1 of the fixture is one short line, so check that OCR read back the
    // words the fixture's own text layer holds rather than counting words.
    const after = extractText(out);
    const expected = [...new Set((extractText(fixture, 0).match(/[A-Za-z]{3,}/g) ?? []).map((w) => w.toLowerCase()))];
    const found = expected.filter((word) => after.toLowerCase().includes(word));
    if (expected.length > 0 && found.length === expected.length) {
      ok(`bundled ocrmypdf added a text layer that matches the page ("${after.slice(0, 60)}")`);
    } else {
      fail(`bundled ocrmypdf text ${JSON.stringify(after.slice(0, 200))} is missing ${JSON.stringify(expected.filter((w) => !found.includes(w)))}`);
    }
  } catch (error) {
    fail(`bundled ocrmypdf lane: ${error.message}\n${error.stderr ?? ""}`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

async function smokeGui(mainBinary) {
  if (!process.env.DISPLAY && !process.env.WAYLAND_DISPLAY) {
    fail("--gui needs a display; run this script under xvfb-run");
    return;
  }
  const logPath = path.join(path.dirname(stderrLogPath()), "shell.log");
  mkdirSync(path.dirname(logPath), { recursive: true });
  const log = createWriteStream(logPath);
  const child = spawn(mainBinary, [], {
    env: cleanEnv({
      // Software rendering: a CI display has no GPU.
      WEBKIT_DISABLE_COMPOSITING_MODE: "1",
      LIBGL_ALWAYS_SOFTWARE: "1",
    }),
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.pipe(log, { end: false });
  child.stderr.pipe(log, { end: false });
  let exitCode = null;
  child.on("exit", (code, signal) => {
    exitCode = code ?? signal;
  });
  await new Promise((resolve) => setTimeout(resolve, GUI_SETTLE_MS));
  if (exitCode === null) {
    ok(`${path.basename(mainBinary)} started and stayed up for ${GUI_SETTLE_MS / 1000}s`);
    try {
      const children = run("pgrep", ["-P", String(child.pid), "-l"]).trim();
      info(`shell child processes: ${children.replace(/\n/g, ", ") || "none"}`);
    } catch {
      info("shell has no child processes yet");
    }
    child.kill("SIGTERM");
  } else {
    fail(`${path.basename(mainBinary)} exited early (${exitCode}); log: ${logPath}`);
  }
  await new Promise((resolve) => setTimeout(resolve, 1000));
  log.end();
  info(`shell log -> ${logPath}`);
}

async function main() {
  if (process.platform !== "linux") {
    console.log("skip  installed-package smoke targets Linux");
    return;
  }
  const args = parseArgs(process.argv.slice(2));
  const pkg = packageName(args);
  const files = installedFiles(pkg);
  const layout = locateLayout(files);
  info(`package ${pkg}: ${files.length} paths installed`);

  if (!layout.engineHost) throw new Error(`no executable raiopdf-engine-host in package ${pkg}`);
  ok(`engine-host installed at ${layout.engineHost}`);
  if (!layout.payloadDir) throw new Error(`no payload/ocr/ocrmypdf in package ${pkg}`);
  ok(`payload installed at ${layout.payloadDir}`);
  if (layout.mainBinary && isExecutableFile(layout.mainBinary)) {
    ok(`${layout.desktop} launches ${layout.mainBinary}`);
  } else {
    fail(`no usable .desktop Exec binary (desktop: ${layout.desktop ?? "none"})`);
  }

  await smokeEngine(layout.engineHost).catch((error) => fail(error.message));
  smokeOcrmypdf(layout.payloadDir);
  if (args.gui && layout.mainBinary) await smokeGui(layout.mainBinary);
}

main().catch((error) => {
  fail(error.message);
  process.exit(1);
});
