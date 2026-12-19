# Changelog

All notable, user-facing changes to RaioPDF are recorded here, newest first. RaioPDF is
a public **alpha** — expect rough edges, and please report anything that trips you up.

The format is loosely based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versions match the app's release tags on GitHub. Dates are the day the signed installer
was published.

Every Windows installer is signed (Certum). Because the certificate is still building
reputation, Windows SmartScreen may show a "Run anyway" prompt on first launch — that
fades as download volume accrues.

## [Unreleased]

### Added

- **A RaioPDF skill for your AI assistant.** `skills/raiopdf/SKILL.md` teaches
  Claude, ChatGPT, or Codex the recommended way to use "Open Raio to AI" for legal
  work — preparing a document for e-filing (letter-size pages, split into parts
  under the portal's size limit), verified redaction, Bates numbering, productions,
  and exhibit binders — and to ask you for the legal choices instead of guessing.
  Setup is in `docs/MCP.md`.
- **"Open Raio to AI" now covers the ChatGPT desktop app and Codex.** The panel
  shows a ready-to-paste `config.toml` entry (the file the ChatGPT desktop app,
  Codex CLI, and the Codex IDE extension all read), the setup prompt walks an
  assistant through it, and `docs/MCP.md` explains why ChatGPT in a browser — which
  only talks to remote servers — can't use a local, loopback-only connector.

### Fixed

- **The bookmark list scrolls on its own.** With a long outline, or while adding
  bookmarks, scrolling the list could scroll the whole window instead, carrying
  the toolbar and its page number out of view. Now only the list moves: the
  document, the page number, and the Add bookmark button stay put, and a new
  bookmark scrolls into view inside the list. The page thumbnails follow the
  same rule.
- **"Open Raio to AI" no longer leaves RaioPDF's engine running after your AI
  client closes.** When Claude Desktop, ChatGPT, or another client quit or
  restarted, the connector never noticed, so it — and the engine it had started,
  up to about 2 GB of memory each time — kept running until you rebooted. The
  connector now shuts down with its client, and on Windows the engine is now tied
  to whatever started it, so it also stops if RaioPDF itself crashes.
- **Prepare for Filing keeps your bookmarks.** Normalizing pages to letter size,
  and splitting a filing into parts under the portal's size limit, used to drop
  every bookmark. Each prepared file now keeps its bookmarks, pointing at the right
  pages, and a split filing gives each part the bookmarks for its own pages. This
  covers documents under 50 MB; larger documents take a separate path that still
  needs the same fix.
- **"Open Raio to AI": the connector's tools can be called again from clients that
  validate against JSON Schema 2020-12.** The tools listed fine, then every call
  failed before reaching RaioPDF with an "unsupported dialect" error naming
  draft-07 in the tool's output schema — the claude.ai cloud client and Cowork
  sessions were affected; Claude Desktop and Claude Code were not. The connector
  now advertises its tool schemas in JSON Schema 2020-12 (the schemas themselves
  are unchanged). Fully quit and reopen your AI client after updating so it
  re-reads the tool list.

### Changed

- **The "Copy setup prompt" text and `docs/MCP.md` now steer an assistant to Claude
  Desktop's own Settings → Developer → Edit Config** instead of guessing a config
  path, and to merge the `raiopdf` entry into the file it opens rather than
  replacing it — that file can hold the app's own settings on some Windows
  installs. The prompt also says plainly that the Claude Code line only works in
  a terminal on the machine RaioPDF is installed on.

## [0.1.6] - 2026-09-09

Seventh public alpha. Headline: **exhibit stamps** — click-to-place "Plaintiff's
Exhibit 12" stickers whose numbers advance on their own, with a designer for building
your own and one-pass renumbering in reading order. Alongside them, **production sets
grow up**: Bates continuation checked against your last production, duplicate detection,
a DAT load file for review platforms, withheld/produced-with-redactions status with a
draft privilege log and Bates-numbered slip sheets, and builds that no longer load every
document into memory at once. Also **drawings, shapes, and callouts stay editable after
you reopen a file**, you can add **several PDFs or a whole folder at once**, and your
own AI assistant can read scrubbed diagnostics when something goes wrong.

### Added

- **Exhibit stamps: design-free "Plaintiff's Exhibit 12" stickers with a number that
  advances as you stamp.** Choose **Exhibit Stamp**, pick a sticker from the gallery —
  each one shows the exact label its next placement will use — and click the page. The
  number moves on by itself, so a stack of exhibits is a run of clicks instead of a run
  of typing. Plaintiff's and Defendant's exhibits keep separate counts. You can set
  where a count resumes, start it over, fix one sticker's label on its own without
  renumbering the set, and design your own stamp. Deleting the sticker you just placed
  gives its number back. Stamps stay live objects after you reopen a file — move,
  resize, or renumber them — until you **Make markup permanent**.
- **Renumber every exhibit stamp of one design at once, in reading order.**
  **Renumber placed stamps...** — on a stamp's card, or by right-clicking any sticker —
  renumbers all of that design's stamps in the open document: page by page, top of the
  page down, and left to right when two share a line. Rotated and upside-down pages are
  read the way you see them on screen, not the way the file stores them. You pick where
  the set starts, the dialog says exactly what it will produce before it runs, and the
  running count picks up after the last one. Stamps already saved in the file are
  renumbered too and written back on save.
- **Exhibit binders can use one of your stamp designs for the labels.** **Combine with
  Exhibits** gains a **Label design** choice: keep the plain text label on the page edge,
  or draw each exhibit's label as one of your exhibit stickers — border, colors, font and
  all — at the same header/footer position and on the same first-page-or-every-page
  setting. The design only lends its look: the letters or numbers still come from the
  binder's own exhibit order, so building a binder never spends numbers from that
  stamp's running count.
- **Design your own exhibit sticker, with a live preview as you build it.** **New
  design...** now opens a full designer instead of a bare name-and-color form: wording,
  numbering style, stacked or inline layout, three size presets or a custom size, font
  and font size, and ink, background, and border colors (or none, for a transparent
  fill or no border at all). Every sticker in the gallery also gets **Edit design...**,
  so you can restyle one you're already using — its running count keeps going exactly
  where it left off, and stamps you've already placed keep the look they had when you
  placed them. **Duplicate** copies a design with a fresh count, the gallery reorders
  with **▲**/**▼**, and **Delete** now asks you to confirm first.
- **Drawings, shapes, and callouts stay editable after you reopen a file.** They already
  came back looking right, but RaioPDF no longer recognized them as its own, so you
  couldn't select, restyle, move, or delete them — only start over. Now they reopen as
  live objects, the way highlights and text boxes already did. **Flatten markup** still
  makes them permanent when that's what you want.
- **You can now add several PDFs at once** in Production Set, Batch Cleanup, and the
  filing packet builder — select multiple files in the picker instead of clicking
  Add PDF once per document. If a few files in the batch can't be added (too large,
  or an unreadable file), the rest still go in and you're told exactly which ones
  didn't.
- **Add a whole folder of PDFs at once** in Production Set, Batch Cleanup, and the
  filing packet builder. **Add Folder** looks through the folder you choose, then asks
  before it adds anything: how many PDFs it found, how many of those are in subfolders
  (include them or not — your choice), and what it left out — files that aren't PDFs,
  hidden files, shortcuts it won't follow out of your folder, and anything it couldn't
  read. Nothing is opened until you say yes. Very large folders stop at 2,000 PDFs and
  tell you so.
- **Production Set can verify where your last production left off.** Click
  **Continue from prior production…**, choose the earlier package's folder, and RaioPDF
  reads that package's own record of what it produced and fills in the prefix, start
  number, and digit width — with a line telling you exactly what it's continuing from.
  Those fields lock while a continuation is active so numbers can't be quietly reused;
  detach to edit freely, or use **Adjust start…** (a one-line reason required) for a
  deliberate gap or a digit-width change. This is a real, checked reading of the prior
  package, not just a remembered number — the quieter "picks up where you left off"
  hint still exists as a fallback, but only this checks the earlier package before
  committing to a number.
- **Production Set: choose where the Bates number and the designation land, and stamp
  a designation on only part of a document.** Open **Stamp placement** to pick from six
  positions (header or footer, crossed with left/center/right) for the Bates number and
  the designation separately, and set a shared font size from 6 to 24pt — the previous
  defaults (Bates in the footer at the right, the designation in the header, centered)
  are unchanged unless you change them. Once a document has a designation, its new
  **Pages** field restricts it to a range you type (e.g. `1-3,7`) instead of the whole
  document; Bates numbers still cover every page. RaioPDF won't build a production where
  the Bates number and the designation share a page edge, or where your chosen text and
  font size wouldn't stay legible (at least 6pt once rendered) on the narrowest page in
  the set — both are caught before anything is written, with a plain explanation of
  what to change. The page range you used is recorded in the production's index and
  manifest so it's visible later, not just in the moment.
- **Production Set now flags duplicate documents before you build.** If two or more
  files in the order have identical content, RaioPDF badges each one "duplicate" as
  you add them and shows how many it found. You choose what happens: **Produce all
  (cross-referenced)** — the default, so nothing is ever silently left out — stamps
  and produces every copy with its own Bates range; **Produce once** stamps and
  produces only the first copy and skips the Bates numbers the others would have used,
  so the sequence stays unbroken. Either way, the duplicate cross-reference is recorded
  in the production's manifest for later review — it never shows up as an extra column
  in the index.
- **Production Set can write a litigation load file your review platform can import.**
  Check **Litigation load file (DAT)** and RaioPDF adds a `production.dat` to the
  package — Relativity-compatible Concordance DAT defaults, with the Bates range,
  confidentiality designation, page count, and file location already filled in for
  every document you produced. It only lists what was actually produced, matching
  the index; a combined PDF or a skipped duplicate never gets a row. This is a DAT
  file only — an image-level cross-reference some platforms also read (an "OPT"
  file) isn't included yet, because that format expects page-by-page images and
  RaioPDF's productions aren't split that way. Package and MCP callers can also set
  a custodian name per document, recorded in the load file; there's no per-document
  custodian field in the app yet, so those rows are blank when you build from here.
- **Production Set can withhold a document or flag it as produced with redactions, and
  writes a draft privilege log.** Each file gets a **Status**: **Produce** (unchanged
  default), **Produce with redactions** — the document is still produced normally
  (RaioPDF applies no redaction itself; redact it first with the **Redact** tool), or
  **Withhold** — the document is left out of the production entirely: never stamped,
  never in the upload folder, the index, or the load file, and it uses none of the
  Bates numbers, so the sequence stays unbroken. Withholding requires a **Privilege
  asserted** basis (e.g. "Attorney-client privilege"); a **Description** is optional.
  Whenever any file is withheld or redacted, RaioPDF writes `draft-privilege-log.csv`
  alongside the production index. **This is a draft, not a filed privilege log** — the
  Date, Doc Type, Author, and Recipients columns are always left blank for you to fill
  in by hand, because a wrong autopopulated privilege log is worse than a sparse one.
  Review and complete it before it's ever used. A duplicate document can't be given
  conflicting statuses (RaioPDF stops and asks you to resolve it before building), and
  withholding the same document twice produces just one log entry.
- **Withheld documents can hold their place with a Bates-numbered slip sheet, so the
  production shows exactly where each one was removed from.** Whenever a file is
  withheld, Production Set now asks how: **Bates-numbered slip sheet in the production
  (default)**, a generated one-page placeholder — "DOCUMENT WITHHELD," the privilege
  asserted, and an optional description — Bates-stamped in the withheld document's own
  place in the sequence, so numbering never has to skip a range; or **Leave out
  entirely**, the prior behavior, where the document (and its Bates number) simply
  never appears. The draft privilege log gains a **Bates** column showing the range a
  slip sheet used, blank when a document was left out entirely. Withholding every
  document in a run and leaving them all out still produces a complete package — the
  draft privilege log, index, and manifest are all written normally; only the upload
  folder is empty.

- **When something goes wrong, you can hand it to your own AI assistant.**
  Alongside **Email a report**, an error now offers **Help diagnose this** — one click
  copies a description of the failure, and you paste it into whatever assistant you
  already use to have it explain the problem and draft either an email or a public bug
  report for you to send. If you don't have a GitHub account it offers to walk you
  through it. A render crash no longer leaves a blank window either: RaioPDF catches it,
  tells you the files on your disk are untouched, and offers both actions.
- **Your AI assistant can read RaioPDF's recent diagnostics — scrubbed, never the raw
  logs.** A new `raiopdf_diagnostics` tool over the MCP connector returns a capped,
  provenance-stamped summary of what recently went wrong. RaioPDF's logs are written raw,
  and on a lawyer's machine a folder name is often a client name and a file name a matter
  name — so this never reads those files directly. It goes through the same redaction the
  app's own export path uses, enforced in code on the way out rather than by asking an
  assistant to be careful. Still no AI in RaioPDF itself.

### Changed

- **An error report now describes the failure you're actually looking at.** Previously
  **Email a report** attached whichever error was recorded most recently, and on most
  failures it never appeared at all. Each failure now carries a short reference id that
  also lands in the log, so the report matches what is on screen — and the button appears
  on the failures that matter. A capability gap, like no desktop engine or a missing OCR
  toolchain, correctly offers no report, because there is nothing to investigate.
- **Document warnings are accurate, and you can close them.** The large-document notice
  had drifted as file-to-file processing grew, and now lists what genuinely does and does
  not work at that size. Streamed flatten attempts get their own warning instead of an
  unrelated one about form filling. Persistent messages — the large-document notice, the
  signature-invalidation banner, the bookmark-removal warning, and the jurisdiction-pack
  integrity banner — each gained an independent close button. Messages where hiding the
  text would leave the screen misleading stay put.
- **Production sets no longer load every document into memory before they start.**
  Each PDF is now opened, stamped, written, and closed one at a time, so a production of
  hundreds of documents uses about as much memory as a production of five. The optional
  single combined production PDF is the one exception — every document has to be open at
  once to merge them — so that option is now capped at 200 documents and says so up
  front; the individually Bates-stamped documents have no such limit. Output files,
  Bates numbering, and manifests are unchanged.
- **A source file that changes on disk mid-production now stops the build** with a
  clear error instead of being produced under a Bates range and hash that describe
  the older version of the file.

### Fixed

- **RaioPDF now waits longer for its engine to start on slower machines.** The app gave
  the bundled engine 20 seconds to come up before reporting a failure, which a cold start
  behind on-access antivirus scanning could miss on slower hardware — leaving the app
  stuck on "Getting things ready…" and then failing, every launch. The limit is now 90
  seconds. Nothing is slower when the engine starts normally: RaioPDF proceeds the moment
  the engine answers, which is usually a second or two.
- **In-app updates no longer fail partway down on slower connections.** The download had
  a ten-minute ceiling on the whole transfer, which effectively demanded about 5 Mbps for
  the roughly 400 MB update — anyone below that hit the same wall on every retry and could
  not update in place. The ceiling is now 60 minutes. If a download does fail, the message
  now tells you what went wrong and how far it got, and points you at the GitHub releases
  page so you can install the update by hand.
- **In-place saves on Windows now wait through brief file locks** from antivirus,
  indexing, and similar background tools instead of failing immediately. If a save
  still fails, the scrubbed diagnostic records which save step failed and the broad
  operating-system error category without including file or folder names.

## [0.1.5] - 2026-07-22

Sixth public alpha. Highlights: **Word import/export on the Mac**, **printing on the
Mac**, printing that always covers the **whole document** (not just the pages on
screen), **Edit Text, Case Caption, and Table of Authorities moving behind an
experimental opt-in**, **faster and safer selected-text edits** on large PDFs, a
**jurisdiction setting that actually switches rule packs**, and stronger guards
against losing unsaved work — plus scanner/Bates/packaging fixes and a round of UI
polish.

### Added

- **Word ↔ PDF on macOS.** Import Word documents, add them alongside PDFs where
  supported, or export a PDF to editable Word using your installed Microsoft
  Word. The first use can request macOS Automation access; if it is denied,
  RaioPDF points to **System Settings > Privacy & Security > Automation** because
  retrying does not show the macOS prompt again. Word availability messages now
  also explain unsupported versions and inactive licenses.
- **Printing on macOS.** The Mac build can now print through the system print pipeline,
  with paper size, sides, and orientation options, a first-page preview, live completion
  status, and real cancellation. (Windows already printed.)
- **Edit Text: "Replace text…" on right-click.** Right-click selected text to replace it
  in place. The old "Find & Replace" entry is renamed to match how it's actually used.

### Changed

- **Edit Text, Case Caption / Cover Page, and Table of Authorities are now off by
  default.** These are RaioPDF's newest, least-battle-tested tools; turn them on in
  **Settings > Experimental features** when you want them. Everything else — organizing,
  annotating, OCR, redaction, Bates numbering, filing prep — stays on as always.
- **Selected text replacements now rebuild only the page they touch,** splicing it into
  a fresh copy instead of rewriting the whole document — faster and safer on large PDFs.
  Bulk find & replace still rebuilds the whole file.
- **Editing a PDF/A file now asks in plain language** whether to make a standard-PDF
  working copy, instead of a more generic warning.
- **The jurisdiction setting is wired for real.** Choosing your jurisdiction now switches
  the e-filing rule pack RaioPDF checks against — Florida, Federal CM/ECF, Georgia, or
  Indiana — instead of always assuming Florida.
- **The sidebar is split into Edit and Annotate groups,** so substantive document tools
  and markup tools are easier to tell apart.
- **Command-bar, tool, and empty-state polish** across the app for a cleaner first-run and
  everyday feel.

### Fixed

- **Selected-text edits now open PDFs chosen from Windows normally.** Windows'
  canonical path spelling was reaching qpdf in a form it could not open, which
  made spot editing fail with a misleading “No such file or directory” error.
- **Printing a derived document now prints all of it.** A document created inside RaioPDF —
  an extracted page range, an OCR/compress/repair result, an imported Word file — used to
  print only the handful of pages visible on screen. It now prints in full, and still
  prompts you to save so the working copy is never lost silently.
- **Closing a tab with unsaved OCR work no longer discards it silently** — you're asked
  to Save, Discard, or Cancel first, the same guard other unsaved edits already had.
- **A same-word match elsewhere on the page could mask a failed selected-text
  replacement.** RaioPDF now verifies the exact spot it edited before calling the
  replacement done.
- **Scanner, Bates, and packaging rough edges** — a set of trust-critical fixes to the
  sensitive-info scanner, Bates numbering, and the batch/packaging flow.
- **Closing or quitting can no longer silently drop unsaved work** — window close and app
  quit now guard against losing edits you haven't saved.
- **Make Searchable no longer cuts long jobs short** — an OCR session limit that could
  truncate large jobs is fixed.
- **Find & Replace no longer leaves a stranded spinner,** and native confirm dialogs that
  were being denied now appear as expected.
- **Scanned PDFs preview correctly on macOS** — a content-security-policy fix that had
  been blocking the preview.

## [0.1.4] - 2026-07-18

Fifth public alpha. Headline: **RaioPDF comes to the Mac** — the first Developer
ID-signed, Apple-notarized macOS (Apple Silicon) build, released alongside the
Windows installer at the same version.

### Added

- **PDF Security.** Create a separate AES-256 protected copy with an open
  password and optional advisory print/copy restrictions, or save an unlocked
  copy of a protected PDF. RaioPDF includes current unsaved edits without changing the
  original, verifies the protected output before reporting success, and never
  stores the password.
- **Highlight-to-redact.** Redaction mode now has a "Select text" sub-mode: highlight
  text with the pointer and each line becomes a marked area, alongside the existing
  draw-a-box and search-text methods. It needs no full-document text extraction, so it
  also works on very large files where search-to-redact isn't available.
- **macOS (Apple Silicon) build.** RaioPDF now ships for Macs with Apple Silicon
  (M-series), distributed as a Developer ID-signed, notarized `.dmg` alongside the
  Windows installer. The landing page and updater pick the right download per
  platform automatically. Intel Macs aren't supported yet.

## [0.1.3] - 2026-07-12

Fourth public alpha. Headline: **two new front-matter tools for briefs** — build a court
**case caption / cover page**, and generate a **Table of Authorities** from the citations
in your brief — plus a round of reliability fixes, including restoring the batch and
packaging tools.

### Added

- **Table of Authorities.** Point RaioPDF at a brief and it finds the legal citations,
  groups them (cases, statutes, rules, and the rest), and builds a Table of Authorities
  with real page numbers and dot leaders. A review workspace lets you check and correct
  what it caught before you insert it — citation detection is assistive, so you stay in
  control. Runs entirely on your machine.
- **Case caption & cover page generator.** Build a court caption or cover page with live
  previews of several styles, then drop it onto the document.
- **A floating markup toolbar** that follows your work, so the annotation tools are within
  reach instead of pinned to the edge of the window.
- **"Email a report" button on error screens.** When something goes wrong, one click
  drafts an email in your own mail app with the details, so reporting a problem doesn't
  mean retyping what happened.
- **Set RaioPDF as your default PDF app.** The installer now registers a Windows file
  association, so you can open PDFs straight into RaioPDF by double-clicking them.

### Changed

- **Big PDFs now get the full toolset.** Large documents that open streamed (rather than
  fully into memory) can now run the same file-to-file operations — split, extract,
  compress, OCR, and the rest — instead of being limited to viewing.
- **Make Searchable keeps the searchable copy when a few pages have thin text over a
  scan.** When normal OCR skips pages that already carry a sliver of text over a scanned
  image, RaioPDF now hands you the searchable copy anyway with a light heads-up naming
  those pages (and pointing to Force OCR to rebuild them), instead of refusing the whole
  result and keeping the original.
- **A freshly OCR'd document now counts as unsaved,** so closing it prompts you to save
  first — the OCR work can't be discarded by accident.

### Fixed

- **The batch and packaging tools work again.** Production sets, batch cleanup, filing
  packets, and streamed binder/save-out — the "run one tool over a set of files" lane —
  were broken in every release up to now; they're restored.
- **Prepare for Filing no longer flattens filled forms and annotations** when it
  normalizes pages to letter size — your form fields and markups survive the resize.
- **No more silent loss of edits, or building the wrong file.** Document and tab state is
  tracked so edits and generated outputs can't quietly disappear or get crossed between
  open documents.
- **Running two copies of RaioPDF at once is safe.** Temporary-file cleanup only touches
  its own instance's files, each window keeps its own crash marker, and the background
  engine shuts down whenever a window closes.
- **The app stays responsive during file work.** File reads and writes moved off the
  interface thread, background engine calls time out instead of hanging, and a
  Bates-numbering resource leak was closed.
- Redaction and stamping now handle accented and other non-ASCII characters correctly,
  and a hidden Microsoft Word process left behind by an interrupted conversion is cleaned
  up.
- Plus various smaller bug fixes and polish across the app.

## [0.1.2] - 2026-07-08

Third public alpha. Headline: **Word support, both directions** — turn a PDF into an
editable Word document, or bring a Word document into RaioPDF as a PDF — all on your own
machine, nothing uploaded.

### Added

- **Export a PDF to editable Word (.docx).** Reflow a PDF back into an editable Word
  document, from the document menu or as a standalone tool. Scanned PDFs get an offer to
  OCR first so there's real text to export. Experimental — check the result before you
  rely on it.
- **Import a Word document (.docx) — a first-class "Import Word Document" menu item.**
  Open a `.docx` straight into RaioPDF as a PDF (you no longer have to add it into an
  already-open document). Before converting, RaioPDF scans for leftover tracked changes
  and comments so a redline doesn't go out by accident.
- **Word features require Microsoft Word, and say so.** Both directions run through your
  own installed copy of Microsoft Word — nothing is uploaded. If Word isn't installed the
  menu items gray out and tell you why, and both are labeled *experimental* since Word's
  conversion is approximate.
- **Update notifications.** An unobtrusive pill appears when a new version is available;
  downloading and installing it stays an explicit, one-tap-at-a-time choice — nothing
  updates behind your back.
- **Prepare for Filing shows per-page OCR progress** instead of a single indefinite
  spinner, so you can see a long scan actually moving.
- **Cancel a long operation.** OCR, Prepare for Filing, and the Word conversions can now
  be cancelled mid-run — the work stops promptly and any tool it started (including a
  hidden Microsoft Word) is shut down, instead of leaving you to wait out a stuck run.

### Changed

- **Progress shows in a docked bar, not a blocking popup.** Long operations now report
  progress in a bar pinned to the bottom of the viewer, with a Cancel button, so your
  document stays visible and you never have to drag a dialog out of the way. Document-facts
  checks show as a loading overlay on the prep checklist instead of a bare spinner.

- **Prepare for Filing always produces your file.** Court/portal rules and the OCR
  quality check are now **advisory** — RaioPDF still warns you, loudly, when a file is
  over a portal's size cap or a page didn't come out cleanly searchable, but it never
  refuses to save. You decide whether to file it.
- **Plainer error and status messages.** Error text, progress toasts, and tooltips were
  rewritten so they read in everyday language and no longer leak the names of internal
  engine components you never chose.
- **Honest PDF/A wording.** RaioPDF now distinguishes a document that genuinely claims
  PDF/A conformance from one that merely passed a check, so the status it shows you means
  what it says.

### Fixed

- Large PDFs opened by drag-and-drop can now run Prepare for Filing (they're staged to a
  temporary working copy on demand).
- Saving edited PDFs back to disk works reliably again.
- Guarded against a stale engine start that could leave an operation hanging.
- Output packages are now written atomically — an interrupted run no longer leaves a
  half-written package behind.
- Fixed an intermittent engine connection failure on Windows (socket error 10035).
- Find & Replace no longer stalls on the first use right after launch.
- Clearer diagnostics when something does go wrong, and a fix for a misleading
  "file not found" message that was really a different problem.
- Plus various smaller bug fixes and polish across the app.

## [0.1.1] - 2026-07-07

Second public alpha. Mostly annotation and editing improvements, plus a few fixes.

### Added

- A right-click menu for annotations that works in every tool mode: pin, delete, or edit
  text on a callout / text box / shape / image; remove a highlight, underline, or
  strike-through; or copy and mark up selected text without switching tools.
- Callouts and text boxes are editable in place — double-click (or right-click → Edit
  text) to change the text. The callout keeps pointing at the same spot.
- Pin an annotation to lock it in place and make it click-through; pinned shapes no longer
  get deleted by a stray click.
- Text-selection highlight / underline / strike-through, with multi-column selections no
  longer painting the gap between columns.
- Movable shapes and signatures; text-box fill color.
- Find & Replace: replace selected text.
- Organize Pages: selectable exhibit cover styles and Insert Slip Sheet.

### Fixed

- Help panel scrolls when its content overflows.
- Landing page leads with features and adds a short FAQ.

## [0.1.0] - 2026-07-06

First public alpha of RaioPDF — a free, open-source, fully on-device PDF suite for law
firms. No cloud, no account, no telemetry, no AI. Everything, including OCR, runs on your
own machine. Windows only for now (macOS later).

### Added

- Day-to-day PDF work: view, organize, OCR, annotate, fill forms, sign.
- Legal workflows: e-filing prep with rule-cited preflight, exhibit binders, verified
  redaction (content actually removed, then confirmed), Bates numbering, a Fla. R. Jud.
  Admin. 2.425 sensitive-info scanner (assistive — always verify), and metadata scrubbing.
- An off-by-default MCP connector so RaioPDF can talk to your own AI agents; no AI runs
  inside the app itself.

[Unreleased]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.6...HEAD
[0.1.6]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/Macrify-LLC/raiopdf/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/Macrify-LLC/raiopdf/releases/tag/v0.1.0
