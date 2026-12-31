# RaioPDF MCP Server

> The "bring your own AI" connector for RaioPDF's local tools.

RaioPDF has **no AI inside** — and this connector doesn't change that. It is an
optional, off-by-default bridge that lets *your own* AI assistant (Claude
Desktop, Claude Code, the ChatGPT desktop app / Codex) operate *your own* local
RaioPDF tools. Everything runs on
your machine: the connector speaks [MCP](https://modelcontextprotocol.io) over
stdio (your AI client launches it as a subprocess — nothing listens on any
network), and every PDF operation runs locally through RaioPDF's bundled engine.
Files never leave your computer.

RaioPDF is the only PDF suite that is both **AI-free** and **first-class
AI-operable**: the toolbox stays deterministic; the AI just drives it.

## Turning it on

It is **off by default**, and the toggle is a real access gate — the connector
refuses to serve any tool until you enable it.

1. In RaioPDF, open **File → Open Raio to AI…** (or Preferences → "Open Raio to
   AI").
2. Flip the toggle on. RaioPDF writes a small enable flag to your user config dir
   (`$XDG_CONFIG_HOME` / `%APPDATA%` / `~/.config` → `me.macrify.raiopdf/mcp-enabled`)
   that the connector checks on startup.
3. Connect your AI client. The easiest way is to click **Copy setup prompt** and
   paste it into your AI assistant — it registers the connector for you and
   confirms it works. Prefer to do it by hand? Copy a config snippet yourself
   (below). Either way, restart the client once it is registered.

Turning the toggle off removes the flag; the connector then serves nothing, even
if it is still registered in your AI client.

## Connecting your AI client

RaioPDF shows the exact snippet with the real binary path once the toggle is on.

**Not sure what to do with these?** In the "Open Raio to AI" panel, **Copy setup
prompt** copies a plain-language prompt you can paste into Claude Code, Claude
Desktop, the ChatGPT desktop app, or any assistant that can follow steps — it
opens the right config file, merges RaioPDF in without disturbing what's already
there, and verifies the connection. The raw snippets below are the manual
alternative.

**Claude Desktop** — in Claude Desktop, open **Settings → Developer → Edit
Config** and merge this into the file it opens (usually
`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "raiopdf": {
      "command": "<path-to>/raiopdf-mcp"
    }
  }
}
```

Use the Edit Config button rather than guessing the path: some Windows installs
keep the file somewhere other than `%APPDATA%\Claude`, and the file it opens may
also hold the app's own settings. Add the `mcpServers` key alongside what is
already there — never replace the file — and back it up first. Then fully quit
Claude Desktop (on Windows, the system-tray icon too) and reopen it. Cowork
sessions started from Claude Desktop pick up the same registration.

**Claude Code**, in a terminal on the same computer:

```
claude mcp add raiopdf -- "<path-to>/raiopdf-mcp"
```

**ChatGPT desktop app / Codex** — the ChatGPT desktop app, Codex CLI, and the
Codex IDE extension share one MCP configuration, `~/.codex/config.toml`
(Windows: `%USERPROFILE%\.codex\config.toml`). Either run, in a terminal on the
same computer:

```
codex mcp add raiopdf -- "<path-to>/raiopdf-mcp"
```

or add this table to the file yourself, then fully quit and reopen the ChatGPT
desktop app:

```toml
[mcp_servers.raiopdf]
command = '<path-to>/raiopdf-mcp'
```

Keep the **single quotes**: a TOML literal string takes a Windows path's
backslashes verbatim, whereas a double-quoted `"C:\Users\..."` is an invalid
escape and the app then refuses to load the whole file. (The snippet RaioPDF
shows you is already quoted this way.) The table key is `mcp_servers`, with an
underscore.

**ChatGPT in a web browser** only connects to *remote* HTTPS MCP servers, and it
can't launch a program on your computer — so it can't use this connector. Don't
try to get around that by exposing the connector to the internet: it is a local
stdio program by design and has no authentication of its own (see the threat
model below). Use the ChatGPT desktop app instead.

More generally, a client that can't launch a program on your computer — a web
browser, a cloud sandbox, a Cowork container — can't run the connector, and
registering it from there does nothing. Register in Claude Desktop, Claude Code,
or the ChatGPT desktop app / Codex on the machine RaioPDF is installed on.

## Recommended workflows skill

The connector gives your AI the tools; the RaioPDF skill
([`skills/raiopdf/SKILL.md`](../skills/raiopdf/SKILL.md)) tells it how to use them
for legal work — preparing a document for e-filing (letter-size pages, split under
the portal's size cap), verified redaction, Bates numbering, productions, and
exhibit binders — and to ask you for the legal choices (court, size limit, Bates
prefix, what to withhold) instead of guessing. It's a plain text file and makes no
calls of its own.

- **Claude (chat, Cowork, Claude Code)** — in Claude Desktop or claude.ai, open
  **Customize → Skills** and upload `SKILL.md` (or a zip of the `raiopdf` folder).
  For Claude Code alone, copy the folder to `~/.claude/skills/raiopdf/`.
- **ChatGPT desktop app / Codex** — copy the folder to `~/.agents/skills/raiopdf/`
  (Windows: `%USERPROFILE%\.agents\skills\raiopdf\`).

## How it works

- The connector is a small stdio server. On the first tool call it lazily spawns
  its **own** engine host (`raiopdf-engine-host`), which starts the bundled
  Stirling engine behind an authenticated loopback proxy and hands the connector
  a per-boot token. The connector talks to that proxy exactly as the app does. It
  shuts the engine down when your AI client disconnects.
- Some tools (binder assembly, Bates numbering, page numbers, split, extract) run
  in-process on the bundled pdf-lib engine and need no engine host at all.
- The app does **not** need to be open — the connector manages its own engine.

## Security / threat model

- **Nothing leaves the machine, nothing listens on the network.** MCP is stdio;
  the engine binds loopback only.
- The authenticated proxy protects the *advertised* engine port with a per-boot
  token. As with the app, the underlying engine port is loopback and this is a
  single-user desktop trust model — another process running as the same user
  could reach loopback services. RaioPDF already trusts the local user.
- **Verified redaction.** `redact_terms` rasterizes the pages (truly removing
  recoverable text) and then verifies with an on-device text check that no
  redacted term remains extractable — it writes the output *only* if that
  verification passes. Nothing is saved on a failed verification. The check is
  garble-aware: text that survives only as corrupted or unmappable glyphs is
  treated as *still present*, biasing the verifier toward failing a clean-looking
  redaction rather than ever passing a leaked one.

## Tools

**28 tools as of 2026-07-26** (the Bates row below covers two). This table is
the canonical list — the README, the landing page, and the macrify.me product
card all quote the count from here; update them when it changes.

| Tool | What it does |
|------|--------------|
| `raiopdf_health` | Check the engine is reachable. |
| `raiopdf_diagnostics` | Read RaioPDF's own recent diagnostics — app, desktop-engine and MCP-engine-host log tails, version, platform — scrubbed of file paths, names and email addresses. Read-only; takes no path. |
| `pdf_page_count` | Count pages in a PDF. |
| `ocr_pdf` | Make a scanned PDF searchable (on-device OCR). |
| `merge_pdfs` | Concatenate PDFs in order. |
| `split_pdf` | Split a PDF into parts under a byte cap. |
| `extract_pages` | Keep only selected pages (original order). |
| `rotate_pages` | Rotate selected pages (multiples of 90°). |
| `compress_pdf` | Produce a smaller copy. |
| `remove_encryption` | Save a decrypted copy of a password- or owner-restricted PDF (you supply the password when one is required). |
| `sanitize_pdf` | Remove JavaScript, attachments, external links. |
| `scrub_metadata` | Remove document metadata. |
| `page_numbers` | Stamp page numbers. |
| `bates_stamp` / `bates_stamp_folder` | Bates numbers on one file, or one continuous sequence across an ordered set. |
| `build_exhibit_binder` | Assemble a main document + ordered, labeled exhibits into one bookmarked binder. |
| `build_cover_page` | Generate a court caption/cover page from case details you provide. |
| `detect_authorities` | Read-only legal authority detector: cases, statutes, rules, and constitutional provisions cited in a PDF, with page hits. |
| `build_production_set` | Build a Bates-numbered discovery production from a document set: confidentiality designations (optionally restricted to a per-source page range via `designationPages`, e.g. `"1-3,7"`), configurable stamp placement and shared font size (`batesPlacement`/`designationPlacement`/`stampFontSizePt` — Bates and the designation can't share a page edge), index files, volume splits. Detects duplicate sources (matching content hash) and reports them as `duplicateGroups`/`duplicateCount`; `duplicateHandling` controls the outcome — `"produce-all"` (default) stamps and produces every occurrence with its own Bates range, `"produce-once"` produces only the first occurrence and omits the rest, consuming no Bates numbers for the omitted copies. Optionally continues the same Bates series from a prior production package (`continueFrom`, manifest-verified), with an explicit-reason override (`continuationOverride`) for a deliberate gap or digit-width change. `includeLoadFiles` (default false) writes a litigation load file (`production.dat`, "Relativity-compatible Concordance DAT defaults" — see [`docs/PRODUCTION-SETS.md`](PRODUCTION-SETS.md)) at the package root; per-source `custodian` populates its CUSTODIAN column. Per-source `status` — `"produce"` (default), `"produce-redacted"`, or `"withhold"` — marks a document withheld or produced with redactions applied upstream (produced NORMALLY — this tool performs no redaction itself; use `redact_terms` first); withholding requires `privilegeAsserted`. `withheldHandling` (default `"slip-sheet"`) controls how a withheld source's canonical occurrence appears: `"slip-sheet"` takes its place with a generated, Bates-stamped one-page placeholder ("DOCUMENT WITHHELD," the privilege asserted, an optional basis) consuming exactly one Bates number in position (`slipSheetCount` reports how many); `"omit"` excludes it entirely before Bates numbers are assigned, consuming none — if every source is withheld under `"omit"`, the build still succeeds as an audit-only package with an empty upload/ and an unchanged Bates sequence. Either status writes a draft `draft-privilege-log.csv` at the package root (`withheldCount`/`redactedCount`/`privilegeLogLocation`; `includeFilenameInPrivilegeLog`, default true; a `Bates` column shows the range a produced row consumed, blank for an omitted withheld row) — a byte-identical duplicate group with conflicting statuses is a pre-output error, and a uniformly-withheld duplicate group produces exactly one slip sheet (or one omission) and one log row. The log is a draft only: `Date`/`DocType`/`Author`/`Recipients` are always blank for manual completion, and it is not ready to serve without review — see [`docs/PRODUCTION-SETS.md`](PRODUCTION-SETS.md). |
| `batch_cleanup` | Run OCR, compression, sanitizing, metadata scrubbing, and filing splits across many PDFs in one queue. |
| `redact_terms` | Redact terms with verified removal (see above). |
| `locate_text` | Read-only text locator: returns page indexes, snippets, and PDF point rectangles for matching text. |
| `highlight_text` | Add live editable highlight annotations from a quote or `locate_text` matches. |
| `underline_text` | Add live editable underline annotations from a quote or `locate_text` matches. |
| `strikethrough_text` | Add live editable strikeout annotations from a quote or `locate_text` matches. |
| `add_comment` | Add a live sticky-note `/Text` comment anchored by text or by page/point. |
| `prepare_for_filing` | Read-only e-filing preflight: page size, orientation, searchable text, file-size caps, PDF/A — each with its rule citation. |
| `build_filing_packet` | Assemble a multi-document filing as one packet with a manifest and per-document rule checks. |

**File-handling rules** every tool follows: absolute paths only; inputs must be
regular files; outputs are never overwritten (a name collision is an error); each
output is written to a temp file and atomically renamed into place, and removed
if the operation fails.

## Reading diagnostics (`raiopdf_diagnostics`)

When something in RaioPDF fails, error surfaces show a short correlation id like
`d-1a2b3c4d`. Pass it as `reference` and the tool returns RaioPDF's recent
diagnostics so you can find that specific failure — the same id appears in the log
tail as `id=d-1a2b3c4d`.

**Prefer this over reading the log files yourself.** RaioPDF's logs are scrubbed
when you *export* them, but written raw. This tool applies the same redaction the
desktop app's export path uses before anything leaves the process. Removed:
Windows, UNC/network-share and POSIX file paths; file names; email addresses;
SSN- and phone-shaped digits; long digit runs; long quoted strings. Log
timestamps are kept on purpose, so events can still be ordered. On a machine
where a folder name is a client name and a file name is a matter name, that
difference is the whole point.

Read-only. It takes **no path parameter**: the only readable location is
RaioPDF's own app-data directory, resolved internally, so it cannot be pointed at
an arbitrary file.

Honest limits, worth knowing before you rely on it:

- **Redaction is best-effort, not a guarantee.** It recognises *shapes*, so a
  client or matter name that appears without a path or a file extension — a bare
  case caption in an error string, a matter number shorter than eight digits — is
  indistinguishable from any other text and can survive. The payload says so in
  `residualRiskNote`. Treat it as something to read before forwarding, not as
  certified-safe.
- **The connector is off by default.** If a user hasn't enabled
  Settings → "Open Raio to AI", this tool isn't available at the moment they hit
  an error. The "works even when the app won't start" property only holds if the
  connector was configured beforehand.
- Log text is capped per log (plus two rotated generations), so a very old
  failure may already have rotated out.

## Annotation workflow

Annotation tools write **real, editable PDF annotations** with appearance
streams. Highlights are `/Highlight`, underlines are `/Underline`, strikeouts
are `/StrikeOut`, and comments are `/Text` sticky notes. They are not permanent
paint unless a later tool flattens annotations.

For precise AI-driven markup, use `locate_text` first:

1. Call `locate_text` with `input` and `query`. It returns `matchCount` plus
   `matches[]` containing `pageIndex` (zero-based), `page` (one-based),
   `snippet`, `rects` in PDF user-space points, and `score`.
2. Pick the intended match or matches from the snippets.
3. Pass those as `matches` to `highlight_text`, `underline_text`, or
   `strikethrough_text` with `input` and a new `output` path.

For straightforward cases, the write tools also accept a quote shortcut:
`quote: "arbitration"` locates exact normalized matches and annotates them
directly. `matchAll` defaults to true; set `matchAll: false` to mark only the
first occurrence. Quote matching is case-insensitive by default, supports
`wholeWord`, and accepts zero-based `pages` to limit the search. If a quote or
comment `anchorText` has no match, the tool returns `NO_MATCH` and writes no
output file.

`locate_text` works from the PDF text layer. Image-only scans need `ocr_pdf`
first; otherwise there is no text layer for an AI client to target. Fuzzy
matching is opt-in on `locate_text` and is meant for review/confirmation before
using explicit `matches` in a write tool.

`add_comment` accepts either `anchorText` or `page`. With `anchorText`, the note
is placed at the first match. With `page`, use one-based `page` and optional
`at: { x, y }` in PDF user-space points; without `at`, the note is placed near
the top-right corner.

## Troubleshooting

- **Every tool is refused with `MCP_DISABLED`.** The gate is off. Turn on
  Settings → "Open Raio to AI" → "Let your AI operate Raio" in RaioPDF; no client
  restart is needed — the connector checks the flag on every call.
- **The tools are listed but the client won't call any of them, citing an
  "unsupported dialect" or `draft-07` in the tool's `outputSchema`.** Versions up
  to 0.1.6 advertised tool schemas in JSON Schema draft-07, which some clients
  (the claude.ai cloud client among them) refuse to validate against. The
  connector now advertises JSON Schema 2020-12; update RaioPDF, then fully quit
  and reopen the client so it re-reads the tool list.
- **Claude Desktop shows the server as failed.** Check the `command` path first:
  the "Open Raio to AI" panel shows the resolved path for this install, and it
  must point at an existing `raiopdf-mcp` binary. With the Linux AppImage it is a
  small launcher script instead; if you moved or replaced the AppImage, open RaioPDF
  once so it can update the script (`docs/LINUX.md`).
- **The ChatGPT desktop app or Codex hangs on its loading screen, or ignores the
  server.** A double-quoted Windows path in `config.toml` is invalid TOML — use
  the single-quoted form above. A server under any table other than
  `mcp_servers` (note the underscore) is silently ignored.

## Notes

- `prepare_for_filing` is an assessment, not an auto-fixer. It reports readiness
  honestly: it will not confirm "ready" for checks it can't verify locally (e.g.
  clerk-stamp geometry, PDF/A) — those are listed as unverified for you to
  confirm.
- No AI runs *inside* RaioPDF or this connector. The intelligence is entirely
  your own client's.

## Packaging (for maintainers)

The connector ships as two executables bundled by the installer alongside the
app, resolved at runtime and shown to the user in the "Open Raio to AI" snippet:

- **`raiopdf-engine-host`** — a Rust binary (workspace member `apps/engine-host`),
  built by `cargo build` and added to the Tauri bundle via `externalBin`.
- **`raiopdf-mcp`** — a small Rust launcher (workspace member
  `apps/mcp-launcher`) added to the Tauri bundle via `externalBin`. The launcher
  starts the bundled Node runtime and the bundled `apps/mcp` entrypoint from the
  installer payload.

  This intentionally uses **bundled Node** instead of Node SEA. SEA would require
  proving the full ESM dependency graph and pdf.js asset loading inside a blob;
  the launcher/runtime split keeps the installed connector inspectable and keeps
  pdf.js assets as ordinary files. `installer/assemble-windows-x64.sh` pins and
  copies `node.exe`, `installer/build-mcp-runtime.mjs` bundles the MCP JS
  entrypoint with `esbuild`, and the MCP pdf.js loader resolves `cmaps/`,
  `standard_fonts/`, and `wasm/` from the installed payload before falling back
  to source `node_modules`.

The UI reads the resolved binary path via the shell's `mcp_status` command
(overridable with `RAIOPDF_MCP_BIN`). In an installed build this resolves the
bundled `raiopdf-mcp.exe`, so the copy buttons show an AI-client-ready command
without requiring a development checkout.
