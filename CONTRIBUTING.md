# Contributing to RaioPDF

RaioPDF is public alpha and solo-maintained, so process is intentionally light. Thanks for taking the time to contribute.

## Before you start

- For anything beyond a small fix (a new feature, a redesign of a workflow, a new dependency), open an issue first to discuss the approach. It's public alpha and things are moving fast, so a quick sync avoids wasted work on either side.
- Check open issues and PRs first — someone may already be on it.
- By contributing, you agree your contribution is licensed under the project's [GPL-3.0 license](LICENSE).

## Project layout

This is a pnpm workspace with a Rust/Tauri shell:

| Path | What it is |
|---|---|
| `apps/` | The Tauri desktop shell + the web UI |
| `engine/` | Vendoring/build scripts for the bundled Stirling-PDF engine |
| `packages/` | Shared TypeScript packages (including the engine sidecar) |
| `installer/` | Windows installer + code-signing config |
| `site/` | Marketing site (raio.macrify.me) |
| `docs/` | Architecture notes |

## Development setup

```bash
corepack enable          # gets you the right pnpm version (see packageManager in package.json)
pnpm install --frozen-lockfile
pnpm dev                 # web UI dev server
pnpm dev:shell           # full Tauri desktop shell
```

Requires Node 24+ and, for the shell, a Rust toolchain (stable) plus the platform build deps used in [`.github/workflows/ci.yml`](.github/workflows/ci.yml) (on Linux: `libayatana-appindicator3-dev`, `libgtk-3-dev`, `librsvg2-dev`, `libwebkit2gtk-4.1-dev`, `patchelf`). Linux CI runs on Ubuntu 26.04, whose runner image already includes the compiler toolchain and other basics; on a fresh machine, start from [Tauri's Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux).

## Before opening a PR

Run what CI runs, so you're not waiting on a red build to find out:

```bash
pnpm -r typecheck
pnpm -r build
pnpm -r test
pnpm -r lint

# Rust shell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- `pnpm install` wires a pre-push hook that runs `pnpm --filter @raiopdf/ui run typecheck`,
  then the fast `pnpm --filter @raiopdf/ui test` unit suite, then ensures Playwright
  Chromium is installed and runs `pnpm --filter @raiopdf/ui test:smoke`.
  For emergencies, bypass it with `git push --no-verify`.
- Keep PRs focused — one logical change per PR is easier to review and easier to revert if something's wrong.
- Write a clear PR description: what changed and why, not just what.
- CI (`Web` + `Shell` jobs) must pass before merge — required checks are enforced on `main`.
- PRs merge as a single squashed commit, so don't worry about tidying up commit-by-commit history within your branch.

## Feature-acceptance canary (touching the app or engine)

RaioPDF's promise is that the **packaged** app does everything it advertises, entirely on
your machine. To keep that true, there's a prerelease runbook that drives the real app
against the real bundled engine and confirms each advertised feature — OCR making a scan
readable, the sensitive-data scanner catching an SSN, filing prep regulating size and
splitting, the exhibit binder stamping and bookmarking, and so on. See
[`docs/RELEASE-CANARY.md`](docs/RELEASE-CANARY.md).

**If your PR touches the web UI (`apps/ui`), the engine sidecar/host, or the payload,** run
it and paste the result into your PR:

```bash
pnpm prepare:shell-bundle   # once, if payload/windows-x64 is not already assembled
pnpm canary
```

Paste the summary line (e.g. `10 passed`) into the PR's canary checklist. If a check goes
red because your change deliberately alters behavior, update the corresponding runbook test
in the same PR and say so. Docs-only, marketing-site (`site/`), or tooling-only PRs can skip
it. This is enforced by convention during review, not by a required CI check (the canary
needs the full payload, which is heavier than the standard CI jobs).

On Linux x86_64, assemble the payload with `pnpm prepare:shell-bundle:linux-x64` instead (see
[`docs/LINUX.md`](docs/LINUX.md) for what it needs), then run `pnpm canary` under a UTF-8 locale.

**Can't run the canary locally?** Add the `run-canary` label to your PR
(or ask a maintainer in a PR comment to add it, or to dispatch the **Canary** workflow on
your branch), then link the green run in your PR in place of the pasted summary line. The
label runs the real-engine canary on **both** a Windows and a macOS arm64 runner. Triggers
and limitations: [`docs/RELEASE-CANARY.md`](docs/RELEASE-CANARY.md), "Running it in CI".

**Nightly macOS coverage.** Two more macOS arm64 jobs run on the nightly/dispatch schedule
(not on PRs): the real-engine canary above, and a **bundled engine-host smoke** that packages
the `.app`, runs the payload/boundary/codesign/architecture integrity gates, and boots the
bundle's own engine-host against its loopback endpoints. Neither is a required check; the
packaged Tauri window and native dialogs stay on the manual real-Mac checklist in
[`docs/RELEASE-CANARY.md`](docs/RELEASE-CANARY.md).

## Reporting bugs

Open a [GitHub issue](https://github.com/Macrify-LLC/raiopdf/issues/new/choose) with:

- What you expected vs. what happened
- Steps to reproduce
- OS/version, and the RaioPDF version if you have a build
- A sample PDF, if the bug is file-specific and you're comfortable sharing it (strip anything sensitive first — this is a legal-document tool, and issues are public)

**Found a security issue?** Don't open a public issue — see [SECURITY.md](SECURITY.md).

## Code of Conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md). Be respectful; disagreements about code are fine, personal attacks aren't.
