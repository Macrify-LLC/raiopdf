<p align="center">
  <img src="site/shared/sun-mark.svg" width="88" height="88" alt="">
</p>

<h1 align="center">RaioPDF</h1>
<p align="center"><strong>A free, fully-local desktop PDF suite for law firms.</strong></p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-1B3A5C.svg"></a>
  <a href="https://github.com/Macrify-LLC/raiopdf/releases/latest"><img alt="Download the latest release" src="https://img.shields.io/github/v/release/Macrify-LLC/raiopdf?label=download&color=2565A0"></a>
  <img alt="Status: public alpha" src="https://img.shields.io/badge/status-public_alpha-D97706.svg">
  <img alt="Platform: Windows and macOS" src="https://img.shields.io/badge/platform-Windows_%7C_macOS-2565A0.svg">
  <img alt="Telemetry: none" src="https://img.shields.io/badge/telemetry-none-166534.svg">
</p>

<p align="center">
  Everything you use Acrobat for, day to day — free, full-featured, and it never leaves your computer.<br>
  Plus the legal workflows Adobe never bothered building.
</p>

<p align="center">
  <a href="#the-philosophy">Philosophy</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#features">Features</a> ·
  <a href="#what-it-is-not">What it isn't</a> ·
  <a href="#how-its-built">How it's built</a> ·
  <a href="#status">Status</a> ·
  <a href="#license">License</a>
</p>

<br>

> **Public alpha — version 0.1.6.** Download the signed alpha for Windows or Apple-Silicon macOS from [GitHub Releases](https://github.com/Macrify-LLC/raiopdf/releases) or from [raio.macrify.me](https://raio.macrify.me), which tracks the latest complete signed release automatically. Linux x86_64 packages (`.deb` and AppImage) are unsigned CI builds for testing; see [docs/LINUX.md](docs/LINUX.md).

## The philosophy

Nothing makes me feel more like a crotchety old man than how software works today. I remember when you got software by someone handing you a floppy disk and that was that. But at some point, software companies realized that they could make unlimited money by renting the software out to users rather than selling it, and that became the only way productivity software was sold. And because software was so technically complicated and expensive to make, customers didn't have much of a choice in the matter.

Nobody at my firm likes dealing with Acrobat. Its bloat stresses computers, its licensing quirks can bring work to a standstill, it constantly pushes features nobody wants to use, and we're paying thousands for the privilege. Editing a file that's already sitting on your own computer shouldn't require an account, a cloud upload, and a cavalcade of minor annoyances. So in this age of agentic coding, I asked how hard it would be to build a fully featured PDF program the old fashioned way. Turns out it's not that hard.

RaioPDF is the other way of doing it: **a full, genuinely useful PDF suite — including the less-glamorous legal stuff like true redaction and Bates numbering — given away for free, running entirely on your own machine, permanently.**

Turns out you don't need a subscription and a login screen to make solid software — you just have to build it. And once someone proves that, "this is just how PDF software works now" stops being true. That's really the point: not to out-feature any particular vendor, but to show a firm doesn't have to just accept whatever terms it's handed for a task this basic.

And because you can just build it yourself, you can add in the functionality you've always wanted and leave out the stuff you don't. Regulating PDFs for e-filing has always been a major annoyance of mine. Some features, like exporting a PDF into size-limited chunks, just don't seem to exist in Acrobat (or I can't find them). Some are buried under a hundred configurations I don't want or understand.

I believe that using Raio is a genuinely **better experience** than using Acrobat. Without the bloat, it's snappier. Without all of the features I've never used, it's less confusing and clunky to operate. And with the additional law practice-specific improvements, a lot of pain points of practice are smoothed out.

This went from an idea to a working prototype in about twelve hours. Not because I'm an engineering prodigy — I'm a lawyer — but because the tools for building solid, deterministic software have gotten game-changingly powerful. If one attorney with a laptop can put a real dent in "free local PDF suite" over the course of an evening, the assumption that you need a giant company and a subscription to get decent software was already on its way out.

The spirit airlines of software is arriving, and even if you don't like it, the Adobes, Microsofts, and others in the world are going to have to start competing with software that is **free, convenient, reliable, and easy to use**.

## What it does

Four ways it fits into an actual day at the firm:

| Moment | What happens |
|---|---|
| **Open it and go** | No account screen, no sign-in, no "create a free account to continue." |
| **Drop in a scan, hit "Make Searchable"** | OCR runs entirely offline — no upload, no wait on a server. And the status bar tells you honestly whether the result can be trusted. |
| **One click, "Prepare for Filing"** | Pick your court's e-filing pack, get a prep checklist and a rule-cited preflight report, normalize every page, and split an oversized file into properly labeled, sequential, portal-compliant parts. |
| **"Combine with Exhibits"** | Assembles a motion or brief with exhibit files in order, auto-stamped ("Exhibit A" — configurable, and optionally drawn as one of your own exhibit sticker designs), auto-bookmarked, with selectable exhibit cover styles. |

## Features

### Core — the everyday stuff

| Capability | What it means |
|---|---|
| View, search, print | Standard reading and navigation, full-document search, keyboard and Ctrl+wheel zoom. The desktop print dialog offers the selected printer's paper sizes and paper sources; see [printing](docs/PRINTING.md). |
| Organize pages | Merge, split, reorder, extract, insert, insert a slip sheet anywhere, rotate, crop, repair |
| **Make Searchable** | Fully offline OCR for scanned documents |
| **Honest text layers** | The status bar tells you whether a document's text is verified searchable, missing, or garbled — and "Fix garbled text" rebuilds a bad text layer offline, refusing to claim success it can't verify |
| **Edit Text** *(experimental; enable in Settings)* | Change the real text in a typed PDF — find & replace across the document (case-sensitive, optional whole-word), or right-click a selection and choose "Replace text..." to change exactly that occurrence. Born-digital documents only (not scans); the text doesn't reflow. In the installed app, selected edits rebuild only that page and splice it into a fresh copy; bulk replacements still rebuild the whole document |
| Annotate | Highlight, underline, strikethrough, freehand draw, shapes and arrows, callouts, text boxes, comments, images — with color, opacity, and stroke-width controls |
| **Exhibit stamps** | Stamp "Plaintiff's Exhibit 12" onto a page with a number that moves on by itself as you stamp. Keep separate counts per stamp design, set where the count resumes, fix a single sticker's label, renumber a whole design's stamps at once in reading order, or design your own. They stay movable and re-numberable after you reopen the file. |
| Fill & sign | Fill existing forms or add reusable text fields and checkboxes to fieldless PDFs; add text, images, and signature stamps; flatten when needed for filing |
| Compress & clean up | Compression, sanitize (strip JavaScript, attachments, external links), watermarks, page numbers, document properties |
| **Word ↔ PDF** *(experimental)* | Import a Word document (with a tracked-changes check first), add Word documents alongside PDFs where supported, or export a PDF back to editable Word. Runs through your own installed, signed-in copy of Microsoft Word. On macOS, Word may open visibly for the conversion; allow RaioPDF under **System Settings > Privacy & Security > Automation** if asked. If you deny it, enable it there before retrying because retrying does not show the prompt again. Formatting is approximate; check the result. |
| PDF Security | Create a separate AES-256 protected copy, with optional advisory print/copy restrictions, or save an unlocked copy of a protected PDF. Unsaved edits can go into the new copy; the original stays untouched. Available in the installed desktop app. |
| In-app help | Built-in, offline help for every tool — the same articles published at [raio.macrify.me/help](https://raio.macrify.me/help/) |
| Native MCP Integration | No AI features (intentional), but ships with a connector so your own AI agents can run supported local tools |
| No catches | No watermarks, no nag screens, ever |

### Legal — the stuff nobody bothered building for lawyers

| Workflow | What it means |
|---|---|
| **Prepare for Filing** | Pick your court, get a prep checklist and a preflight report with the actual rule citations, normalize pages to the portal's requirements, and split an oversized file into properly labeled sequential parts |
| **Jurisdiction packs** | E-filing rules for the Florida Courts E-Filing Portal, Federal CM/ECF, Georgia (eFileGA and PeachCourt), and Indiana (IEFS) — every constraint cites its authority and the date it was last verified. Guidance, not legal advice. |
| **Filing packet builder** | Assemble a multi-document filing as one packet with a manifest — including checks from your jurisdiction pack, like Florida's certificate-of-conferral requirement on motions (Fla. R. Civ. P. 1.202) |
| **Case caption & cover page** *(experimental; enable in Settings)* | Fill a case caption once, choose a local caption style with live previews, save it as a PDF, or put it at the front of the open document |
| **Table of Authorities** *(experimental; enable in Settings)* | Scan a brief for cited cases, statutes, rules, and constitutional provisions, review the hits, fix or merge them, then save the finished table or drop it onto the front of the PDF |
| **Combine with Exhibits** | Assembles a motion or brief with exhibit files in order, auto-stamped — as a plain edge label or as one of your own exhibit sticker designs — auto-bookmarked, with selectable slip-sheet cover styles and an optional generated index |
| **Production sets** | Build a Bates-numbered discovery production from a document set — confidentiality designations, index files, volume splits, an optional Relativity-compatible DAT load file, one package out. Withhold a document or flag it as produced with redactions (applied upstream, not by RaioPDF) and it writes a draft privilege log — a draft only, with the Date/Doc Type/Author/Recipients columns always left for you to fill in by hand. A withheld document holds its place by default with a generated, Bates-numbered slip-sheet placeholder marking where it was removed from — or leave it out entirely if you'd rather |
| **Bates numbering** | Across an entire document set, in one pass — one continuous sequence across a whole folder |
| **Batch cleanup** | Queue OCR, compression, sanitizing, metadata scrubbing, and filing splits across many PDFs at once, against your jurisdiction pack |
| **True redaction** | Content is actually removed and verified by re-extraction — not a black box drawn over text that's still underneath. Mark what to remove by drawing a box, searching for text, or highlighting text with the pointer. The verifier is garble-aware, so a broken text layer can't fake a clean result; if verification fails, no output is written. |
| **Sensitive-info scanner** | Assistive detection of SSNs and account numbers your jurisdiction's rules say shouldn't be in filings (in Florida, Fla. R. Jud. Admin. 2.425). Just a flag — this is vibe coded and you should never trust AI with legal reasoning. |
| **Metadata scrubbing** | Before production or filing |

Everything above is implemented and working in the public alpha today. Expect rough edges, and please report anything that breaks. See [Status](#status).

## What it is not

- **Not "AI-powered."** No AI features built into RaioPDF — if I wanted an AI summary I could go to a million other more useful places first.
- **Not stable software yet.** This is a public alpha: usable, public, and versioned, but still early.
- **Not on Intel Macs yet.** The macOS build targets Apple Silicon (M-series); Intel support depends on demand.
- **Not trying to win a features arms race.** This isn't about beating anyone spec-for-spec — it's about proving the free, local, and genuinely **competitive** alternative can exist at all.
- **Not phoning home with your files.** No telemetry, no background analytics, no document upload. RaioPDF's only automatic internet access is a signed update check against GitHub Releases; everything that touches your PDFs stays on your machine. If it ever crashes, it asks — once — whether to report it, your choice of two ways: open a pre-filled GitHub issue in your browser, or save the report to a file you can email in yourself (no account needed). Either way you review every word before anything is sent, and you can switch the prompt off entirely. When a smaller thing goes wrong, an error message offers the same choice plus a third option — **Help diagnose this**, which copies a description of the problem to your clipboard so you can paste it into whichever AI assistant you already use. RaioPDF still has no AI in it and sends nothing; putting text on the clipboard is all it does. File paths (network shares included), file names, email addresses and SSN-, phone- or account-shaped numbers are removed first — by the same redaction the diagnostics export uses — though it matches patterns rather than reading meaning, so give it a glance before you paste it anywhere.

## How it's built

```mermaid
flowchart LR
    UI["Desktop UI\n(Tauri + React)"] --> Engine["PdfEngine\ninterface"]
    Engine --> Local["engine-local\n(pdf-lib, in-process)"]
    Engine --> Sidecar["engine-sidecar\n(bundled Stirling-PDF, localhost)"]
    UI --> OCR["Bundled OCR toolchain\n(Tesseract + Ghostscript + OCRmyPDF)"]

    style UI fill:#2565A0,color:#fff,stroke:none
    style Engine fill:#3AA0D8,color:#fff,stroke:none
    style Local fill:#EDF4FB,color:#0B1A2E,stroke:#D4DFEE
    style Sidecar fill:#EDF4FB,color:#0B1A2E,stroke:#D4DFEE
    style OCR fill:#EDF4FB,color:#0B1A2E,stroke:#D4DFEE
```

A [Tauri](https://tauri.app) desktop shell with a custom UI built to feel familiar from the first click, running the MIT-licensed [Stirling-PDF](https://github.com/Stirling-Tools/Stirling-PDF) backend engine as a bundled localhost sidecar — no Docker, no Java setup, it's all inside the installer — plus a bundled Tesseract/Ghostscript/OCRmyPDF toolchain for fully offline OCR.

Everything in that diagram runs on your machine. Document operations do not talk to the internet; the desktop app only reaches GitHub for signed update checks. See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the full breakdown, including how the Stirling-PDF engine is vendored and scrubbed to its MIT-licensed core only ([`docs/ENGINE-VENDORING.md`](docs/ENGINE-VENDORING.md)).

Optionally, an off-by-default "bring your own AI" connector — bundled right in the installer — lets your own AI assistant (Claude Desktop / Claude Code / the ChatGPT desktop app and Codex) operate RaioPDF's local tools over [MCP](https://modelcontextprotocol.io): 28 tools covering OCR, verified redaction, Bates stamping, exhibit binders, court caption cover pages, authority detection, production sets, filing packets, batch cleanup, e-filing preflight, and reading RaioPDF's own scrubbed diagnostics when something goes wrong. Still entirely on-device, no AI inside RaioPDF itself. An optional [skill](skills/raiopdf/SKILL.md) teaches your assistant the recommended legal workflows (e-filing prep, redaction, Bates, productions, binders). See [`docs/MCP.md`](docs/MCP.md).

## Status

**Public alpha, version 0.1.6.** Built in the open — the features above are implemented and working in the packaged Windows and Apple-Silicon macOS alphas; none of this is a roadmap slide, but the first public builds should still be treated as early software. The Windows installer is Certum-signed and the macOS build is Developer ID-signed and notarized; signed update checks are wired into the desktop app.

The landing page at [raio.macrify.me](https://raio.macrify.me) tracks the live GitHub release automatically, so the download link points at the current signed installer for the visitor's platform when the complete signed release asset set is present. Canonical downloads live on [GitHub Releases](https://github.com/Macrify-LLC/raiopdf/releases).

What changed in each release is recorded in [`CHANGELOG.md`](CHANGELOG.md).

## License

RaioPDF is licensed under [GPL-3.0](LICENSE). It bundles third-party components under their own licenses (MIT Stirling-PDF engine, Apache-2.0 Tesseract and PDF.js, AGPL Ghostscript, and others) — see [`licenses/THIRD-PARTY.md`](licenses/THIRD-PARTY.md) for full third-party notices.

## Support

- **Known issues:** skim the [pinned Known Issues list](https://github.com/Macrify-LLC/raiopdf/issues/158) before filing a bug — the rough edge you hit may already be tracked.
- Bugs and feature requests: [GitHub Issues](https://github.com/Macrify-LLC/raiopdf/issues)
- Email: support@macrify.me *(best effort — this is free, community-supported software)*

---

<p align="center">
  Published as a public good and also to swag on em by<br><br>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/assets/macrify-wordmark-light.png">
    <img src="site/assets/macrify-wordmark.svg" height="26" alt="Macrify">
  </picture>
</p>
