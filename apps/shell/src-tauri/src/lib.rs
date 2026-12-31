#[cfg(target_os = "linux")]
mod appimage;
mod diagnostics;
#[cfg(feature = "e2e-webdriver")]
mod e2e_dialog;
mod instance;
#[cfg(target_os = "macos")]
mod macos_termination;
#[cfg(target_os = "macos")]
mod macos_word_automation;
mod mcp;
mod path_ops;
mod print;
mod range_read;
mod sidecar;
mod word;

use diagnostics::AppDiagnostics;
use engine_sidecar_core::{docx_scan, word_ops as core_word};
use range_read::{
    large_doc_threshold_bytes, range_call_cap_bytes, read_file_range, snapshot_file, FileSnapshot,
    RangeReadError,
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};
use tauri::{
    menu::{Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder},
    Emitter, Manager,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

const MENU_EVENT: &str = "raiopdf-menu";
const MENU_EXIT: &str = "file:exit";
/// The macOS app-menu Quit item (Cmd+Q). A custom item rather than the
/// predefined Quit: the predefined item sends `terminate:` straight to the
/// system, which skips the run loop entirely, so an unsaved-work check could
/// never run. Routing it through `on_menu_event` makes quit interceptable.
const MENU_QUIT: &str = "app:quit";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct NativeMenuState {
    has_document: bool,
    can_undo: bool,
    word_available: bool,
}

#[derive(Default)]
struct NativeMenuStateStore(Mutex<HashMap<String, NativeMenuState>>);

/// Whether the webview currently holds unsaved work (any dirty tab, pending
/// annotation edits, or unapplied redaction marks). The UI reports every
/// change of its dirty aggregate via `set_unsaved_state`; the native quit
/// path consults it before exiting so a menu quit can't silently discard
/// work. One app instance owns exactly one document window ("Open in New
/// Window" spawns a separate process), so a single flag is enough.
#[derive(Default)]
struct UnsavedWorkState {
    unsaved: AtomicBool,
    /// Guards against stacking confirm dialogs when quit is requested again
    /// while a confirm is already on screen (e.g. mashing Cmd+Q).
    quit_prompt_active: AtomicBool,
    /// AppKit is waiting for `replyToApplicationShouldTerminate:`. This can
    /// become true after a Dock Quit arrives while the custom menu's prompt is
    /// already open, so that prompt must reply to AppKit instead of calling
    /// `app.exit()` directly.
    #[cfg(target_os = "macos")]
    macos_termination_pending: AtomicBool,
}
#[cfg(target_os = "macos")]
const OPENED_PDF_EVENT: &str = "raiopdf-opened-pdf";
/// Documents Finder hands us before `setup` has managed the app state.
///
/// Launching by double-clicking a PDF delivers the open-documents Apple Event
/// before the setup hook runs, so `State::<T>()` — which panics when its type
/// isn't managed yet — would fire inside tao's Objective-C `application_open_urls`
/// callback. A panic cannot unwind across that frame, so it aborts the process
/// instead of opening the document. Park the path here and let `setup` drain it
/// once the state it needs exists.
#[cfg(target_os = "macos")]
static EARLY_OPENED_PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
#[cfg(target_os = "macos")]
const STATE_NOT_READY: &str = "app state not ready yet";
const HEADER_FILE_GRANT: &str = "x-raio-file-grant";
const HEADER_DIRECTORY_GRANT: &str = "x-raio-directory-grant";
const HEADER_SUGGESTED_NAME: &str = "x-raio-suggested-name";
const HEADER_FILE_NAME: &str = "x-raio-file-name";
const HEADER_EXCLUDED_FILE_GRANTS: &str = "x-raio-excluded-file-grants";
const HEADER_DROPPED_PDF_SIZE: &str = "x-raio-dropped-pdf-size";
const HEADER_DROPPED_PDF_TOKEN: &str = "x-raio-dropped-pdf-token";
const MAX_DROPPED_UPLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_IN_FLIGHT_DROPPED_UPLOADS: usize = 4;
/// Hard ceiling on the PDFs one folder scan will collect. A folder add is a
/// convenience over picking files by hand, not a corpus importer: past this the
/// walk stops and the confirm dialog says the folder was truncated, instead of
/// walking a whole drive and minting thousands of grants.
const MAX_FOLDER_SCAN_PDFS: usize = 2_000;
/// How many unconfirmed folder scans may be held at once. Oldest is evicted.
const MAX_OUTSTANDING_FOLDER_SCANS: usize = 4;
/// How many names a scan reports for unreadable entries.
const MAX_PERMISSION_FAILURE_EXAMPLES: usize = 3;

#[derive(Default)]
struct PendingPdfBytes {
    next_token: AtomicU64,
    bytes: Mutex<HashMap<String, Vec<u8>>>,
}

struct UploadState {
    temp_dir: PathBuf,
    file_path: PathBuf,
    file: fs::File,
    bytes_written: u64,
    expected_total: u64,
    sanitized_name: String,
}

#[derive(Default)]
struct DroppedUploads {
    uploads: Mutex<HashMap<String, UploadState>>,
}

/// Grant-time state for one shell-issued file grant. The snapshot is the
/// drift baseline for ranged reads: `read_pdf_range` refuses to serve bytes
/// from a file whose `{len, mtime}` no longer match [R1-5].
#[derive(Clone)]
struct FileGrantEntry {
    path: PathBuf,
    snapshot: Option<FileSnapshot>,
}

#[derive(Default)]
struct FileGrants {
    paths: Mutex<HashMap<String, FileGrantEntry>>,
}

#[derive(Default)]
struct DirectoryGrants {
    paths: Mutex<HashMap<String, PathBuf>>,
}

#[derive(Default)]
struct StartupPdf {
    pending: Mutex<VecDeque<OpenedPdf>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenedPdf {
    name: String,
    file_grant: String,
    size_bytes: u64,
    /// Present only below the large-doc threshold; large files are never
    /// materialized (`fs::read`) — the UI streams them via `read_pdf_range`.
    bytes_token: Option<String>,
    /// The shell-owned threshold, echoed so UI and shell agree on the branch.
    threshold_bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedPdf {
    name: String,
    file_grant: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedDocx {
    name: String,
    file_grant: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedDirectory {
    grant: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedPdf {
    grant: String,
    name: String,
    size_bytes: u64,
    source: PickedAddSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    markup_scan: Option<docx_scan::MarkupScan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    converted_from_grant: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedPdfs {
    files: Vec<PickedPdf>,
    threshold_bytes: u64,
    /// Files the pick could not serve (vanished between dialog and stat,
    /// unreadable metadata, grant failure). One bad file must not reject the
    /// rest of a multi-select batch.
    skipped: Vec<SkippedPick>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkippedPick {
    name: String,
    message: String,
}

/// What one folder scan found. Deliberately grant-free: a scan issues NO file
/// grants, so browsing a folder the user then cancels out of hands the WebView
/// nothing. Grants are minted only by `claim_folder_scan`, for the scope the
/// user actually confirmed.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderScanSummary {
    token: String,
    folder_name: String,
    total_pdfs: usize,
    top_level_pdfs: usize,
    subfolder_pdfs: usize,
    /// Files that are not PDFs.
    skipped_non_pdf: usize,
    /// Hidden entries (dot-prefixed anywhere; also the Windows hidden attribute).
    /// Hidden folders are not descended into.
    skipped_hidden: usize,
    /// Symlinks and Windows reparse points the scan refused to follow. Reported
    /// separately so a skipped subtree is visible rather than silently missing.
    skipped_links: usize,
    /// Entries that could not be read or stat'ed (permissions, vanished mid-walk).
    permission_failures: usize,
    /// A few names from `permission_failures`, for an honest UI line.
    permission_failure_examples: Vec<String>,
    /// The walk stopped at `MAX_FOLDER_SCAN_PDFS`; more PDFs exist below.
    truncated: bool,
}

/// One PDF a folder scan found, with the sort key used to keep scan order
/// deterministic across platforms and filesystems.
#[derive(Clone)]
struct ScannedPdf {
    path: PathBuf,
    /// Path relative to the scanned root, `/`-joined; the sort key is its
    /// lowercase form with the original as tiebreak.
    relative: String,
    in_subfolder: bool,
}

#[derive(Default)]
struct FolderWalkOutcome {
    files: Vec<ScannedPdf>,
    skipped_non_pdf: usize,
    skipped_hidden: usize,
    skipped_links: usize,
    permission_failures: usize,
    permission_failure_examples: Vec<String>,
    truncated: bool,
}

/// A completed scan held for the user's confirm step. Only the paths survive —
/// the counts already went to the UI with the summary.
struct FolderScan {
    files: Vec<ScannedPdf>,
    /// The scanned folder's canonical (all-symlinks-resolved) path, captured
    /// once at scan time. `claim_folder_scan` re-canonicalizes each file
    /// against this root so a claim can never grant a path that has escaped
    /// the folder the user approved, even if a file or an ancestor directory
    /// was swapped for a symlink between the scan and the confirm.
    canonical_root: PathBuf,
}

/// Outstanding scans, oldest first. Bounded: a scan the user never confirms
/// costs a path list, and only `MAX_OUTSTANDING_FOLDER_SCANS` of those can
/// exist at once (the oldest is dropped to make room).
#[derive(Default)]
struct FolderScans {
    scans: Mutex<VecDeque<(String, FolderScan)>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedPdfForWord {
    grant: String,
    name: String,
    size_bytes: u64,
}

/// A single `.docx` the user picked to import (convert to PDF and open). Carries
/// the tracked-changes scan so the UI can gate final-vs-show-markup before the
/// conversion, mirroring the docx add-into-existing-PDF flow.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedDocxForImport {
    grant: String,
    name: String,
    size_bytes: u64,
    markup_scan: docx_scan::MarkupScan,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum PickedAddSource {
    Pdf,
    Docx,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocxAddInput {
    grant: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocxAddBatchResult {
    files: Vec<PickedPdf>,
    errors: Vec<DocxAddError>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocxAddError {
    grant: String,
    name: String,
    code: String,
    message: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DocxConvertProgressPayload {
    index: usize,
    total: usize,
    file: String,
    phase: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DocxConvertDonePayload {
    index: usize,
    total: usize,
    file: String,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    grant: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

const DOCX_CONVERT_PROGRESS_EVENT: &str = "docx-convert:progress";
const DOCX_CONVERT_FILE_DONE_EVENT: &str = "docx-convert:file-done";
// This phase is intentionally neutral: the conversion may reuse a user-open
// Word instance, so reporting "startingWord" would be false.
const DOCX_CONVERT_PREPARING_PHASE: &str = "preparing";

impl PendingPdfBytes {
    fn insert(&self, bytes: Vec<u8>) -> Result<String, String> {
        let token = self.next_token.fetch_add(1, Ordering::Relaxed).to_string();
        let mut pending = self.bytes.lock().map_err(|_| {
            "RaioPDF hit an internal error opening that file. Reopen it and try again."
        })?;
        pending.insert(token.clone(), bytes);
        Ok(token)
    }

    fn remove(&self, token: &str) -> Result<Vec<u8>, String> {
        let mut pending = self.bytes.lock().map_err(|_| {
            "RaioPDF hit an internal error opening that file. Reopen it and try again."
        })?;
        pending.remove(token).ok_or_else(|| {
            "RaioPDF couldn't process this PDF. It may be corrupt or unsupported.".to_string()
        })
    }
}

impl DroppedUploads {
    fn begin_upload(
        &self,
        path_ops_root: &Path,
        expected_total: u64,
        file_name: &str,
    ) -> Result<String, String> {
        if expected_total > MAX_DROPPED_UPLOAD_BYTES {
            return Err("Dropped PDF is too large to prepare for filing".to_string());
        }

        let root = canonical_path_ops_root(path_ops_root)?;
        let sanitized_name = sanitize_pdf_file_name(file_name);
        let mut uploads = self
            .uploads
            .lock()
            .map_err(|_| "Dropped PDF upload lock poisoned".to_string())?;

        if uploads.len() >= MAX_IN_FLIGHT_DROPPED_UPLOADS {
            return Err("Too many dropped PDF uploads are already in progress".to_string());
        }

        for _ in 0..16 {
            let token = Uuid::new_v4().to_string();
            if uploads.contains_key(&token) {
                continue;
            }

            let temp_dir = root.join(&token);
            match engine_sidecar_core::path_ops::create_private_dir(&temp_dir) {
                Ok(()) => {}
                Err(_error) if temp_dir.exists() => continue,
                Err(error) => {
                    return Err(format!("Failed to create dropped PDF temp folder: {error}"));
                }
            }
            // Upload staging shares the path-ops root — mark ownership so a
            // concurrently-starting instance's sweep leaves it alone.
            path_ops::mark_dir_owned_by_current_instance(&temp_dir);

            match create_upload_state(&root, temp_dir, sanitized_name.clone(), expected_total) {
                Ok(state) => {
                    uploads.insert(token.clone(), state);
                    return Ok(token);
                }
                Err(error) => {
                    let _ = fs::remove_dir_all(root.join(&token));
                    return Err(error);
                }
            }
        }

        Err("RaioPDF couldn't prepare that PDF. Try again.".to_string())
    }

    fn append_upload(&self, token: &str, bytes: &[u8]) -> Result<(), String> {
        let mut uploads = self
            .uploads
            .lock()
            .map_err(|_| "Dropped PDF upload lock poisoned".to_string())?;
        let upload = uploads
            .get_mut(token)
            .ok_or_else(|| "Dropped PDF upload token not found".to_string())?;
        let chunk_len = u64::try_from(bytes.len())
            .map_err(|_| "Dropped PDF upload chunk is too large".to_string())?;
        let next_len = upload
            .bytes_written
            .checked_add(chunk_len)
            .ok_or_else(|| "Dropped PDF upload size overflow".to_string())?;

        if next_len > upload.expected_total {
            return Err("RaioPDF couldn't prepare that PDF. Try again.".to_string());
        }

        upload.file.write_all(bytes).map_err(|error| {
            format!(
                "Failed to write dropped PDF at {}: {error}",
                upload.file_path.to_string_lossy()
            )
        })?;
        upload.bytes_written = next_len;
        Ok(())
    }

    fn finish_upload(
        &self,
        token: &str,
        path_ops_root: &Path,
        file_grants: &FileGrants,
    ) -> Result<OpenedPdf, String> {
        let root = canonical_path_ops_root(path_ops_root)?;
        // Take the entry out of the map up front: whether this finish succeeds
        // or fails, the slot must be released. A failed finish used to leave
        // the entry behind, permanently pinning one of the
        // MAX_IN_FLIGHT_DROPPED_UPLOADS slots (plus its temp file) until the
        // app restarted.
        let mut upload = {
            let mut uploads = self
                .uploads
                .lock()
                .map_err(|_| "Dropped PDF upload lock poisoned".to_string())?;
            uploads
                .remove(token)
                .ok_or_else(|| "Dropped PDF upload token not found".to_string())?
        };

        let finished = (|| {
            if upload.bytes_written != upload.expected_total {
                return Err("Dropped PDF upload is incomplete".to_string());
            }

            upload.file.flush().map_err(|error| {
                format!(
                    "Failed to flush dropped PDF at {}: {error}",
                    upload.file_path.to_string_lossy()
                )
            })?;
            upload.file.sync_all().map_err(|error| {
                format!(
                    "Failed to sync dropped PDF at {}: {error}",
                    upload.file_path.to_string_lossy()
                )
            })
        })();

        let UploadState {
            temp_dir,
            file_path,
            file,
            sanitized_name,
            ..
        } = upload;
        drop(file);

        let result = finished.and_then(|()| {
            opened_pdf_for_temp_upload(&file_path, &root, &sanitized_name, file_grants)
        });
        if result.is_err() {
            // A failed finish releases its staging dir exactly like an abort.
            let _ = fs::remove_dir_all(&temp_dir);
        }
        result
    }

    fn abort_upload(&self, token: &str) -> Result<(), String> {
        let upload = {
            let mut uploads = self
                .uploads
                .lock()
                .map_err(|_| "Dropped PDF upload lock poisoned".to_string())?;
            uploads
                .remove(token)
                .ok_or_else(|| "Dropped PDF upload token not found".to_string())?
        };

        let UploadState { temp_dir, file, .. } = upload;
        drop(file);
        fs::remove_dir_all(&temp_dir).map_err(|error| {
            format!(
                "Failed to delete dropped PDF temp folder at {}: {error}",
                temp_dir.to_string_lossy()
            )
        })
    }

    #[cfg(test)]
    fn upload_temp_dir(&self, token: &str) -> Option<PathBuf> {
        self.uploads
            .lock()
            .ok()
            .and_then(|uploads| uploads.get(token).map(|upload| upload.temp_dir.clone()))
    }
}

impl FileGrants {
    /// Issue a grant, snapshotting `{len, mtime}` best-effort so ranged reads
    /// have a drift baseline. Grants whose file could not be stat'ed still
    /// resolve to a path (save flows need that) but refuse ranged reads.
    fn grant(&self, path: PathBuf) -> Result<String, String> {
        let snapshot = snapshot_file(&path).ok();
        self.grant_with_snapshot(path, snapshot)
    }

    /// Issue a grant with a caller-supplied drift baseline. The open path uses
    /// this to mint the grant from the snapshot it already verified the read
    /// bytes against, so a file replaced between that verification and grant
    /// issuance can't leave the WebView holding old bytes while the grant
    /// baseline describes the replacement.
    fn grant_with_snapshot(
        &self,
        path: PathBuf,
        snapshot: Option<FileSnapshot>,
    ) -> Result<String, String> {
        let grant = Uuid::new_v4().to_string();
        let mut paths = self.paths.lock().map_err(|_| "File grant lock poisoned")?;
        paths.insert(grant.clone(), FileGrantEntry { path, snapshot });
        Ok(grant)
    }

    fn resolve(&self, grant: &str) -> Result<PathBuf, String> {
        Ok(self.resolve_entry(grant)?.path)
    }

    fn resolve_entry(&self, grant: &str) -> Result<FileGrantEntry, String> {
        let paths = self.paths.lock().map_err(|_| "File grant lock poisoned")?;
        paths
            .get(grant)
            .cloned()
            .ok_or_else(|| "File grant not found".to_string())
    }

    /// Every path the table currently grants, sorted. For tests that assert on
    /// the grant table as a whole rather than on one grant — a folder scan must
    /// not add to it at all, and a claim must add exactly the confirmed scope.
    #[cfg(test)]
    fn granted_paths(&self) -> Vec<PathBuf> {
        let paths = self.paths.lock().expect("file grant lock");
        let mut granted: Vec<PathBuf> = paths.values().map(|entry| entry.path.clone()).collect();
        granted.sort();
        granted
    }

    /// Drop a grant (used when a path-op temp output is released). Best-effort:
    /// a poisoned lock just leaves the entry behind for the startup sweep.
    fn remove(&self, grant: &str) {
        if let Ok(mut paths) = self.paths.lock() {
            paths.remove(grant);
        }
    }
}

impl DirectoryGrants {
    fn grant(&self, path: PathBuf) -> Result<String, String> {
        let grant = Uuid::new_v4().to_string();
        let mut paths = self
            .paths
            .lock()
            .map_err(|_| "Directory grant lock poisoned")?;
        paths.insert(grant.clone(), path);
        Ok(grant)
    }

    fn resolve(&self, grant: &str) -> Result<PathBuf, String> {
        let paths = self
            .paths
            .lock()
            .map_err(|_| "Directory grant lock poisoned")?;
        paths
            .get(grant)
            .cloned()
            .ok_or_else(|| "Directory grant not found".to_string())
    }

    /// How many folder-wide grants are outstanding. Used by the folder-add
    /// tests to assert that picking a folder never hands the renderer authority
    /// over the folder itself — only over the files it confirmed.
    #[cfg(test)]
    fn outstanding(&self) -> usize {
        self.paths.lock().expect("directory grant lock").len()
    }
}

impl StartupPdf {
    fn push(&self, pdf: OpenedPdf) -> Result<(), String> {
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| "Startup PDF lock poisoned".to_string())?;
        pending.push_back(pdf);
        Ok(())
    }

    fn take(&self) -> Result<Option<OpenedPdf>, String> {
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| "Startup PDF lock poisoned".to_string())?;
        Ok(pending.pop_front())
    }
}

fn opened_pdf_for_path(
    path: PathBuf,
    pending_pdf_bytes: &PendingPdfBytes,
    file_grants: &FileGrants,
) -> Result<OpenedPdf, String> {
    require_pdf_extension(&path)?;

    // Stat first: the branch between "materialize bytes" and "stream by
    // range" is decided before any read, so a 283 MB filing never touches
    // the heap on open.
    let threshold_bytes = large_doc_threshold_bytes();
    let size_bytes = fs::metadata(&path)
        .map_err(|_| READ_PDF_ERROR.to_string())?
        .len();

    // Snapshot BEFORE any read so the grant is minted from exactly this baseline
    // (below threshold: the bytes handed to the WebView; above: the file streamed
    // by range). The file-based engine route (path_ops) trusts that a clean
    // memory document's in-WebView bytes and its on-disk grant file match; an
    // external replace during open would otherwise desync them and let an op
    // process content the user never saw.
    let snapshot_before = snapshot_file(&path).ok();
    let bytes_token = if size_bytes < threshold_bytes {
        let bytes = fs::read(&path).map_err(|_| READ_PDF_ERROR.to_string())?;
        if let Some(before) = snapshot_before {
            let after = snapshot_file(&path).map_err(|_| READ_PDF_ERROR.to_string())?;
            if after != before {
                return Err("This file changed while it was being opened — reopen it.".to_string());
            }
        }
        Some(pending_pdf_bytes.insert(bytes)?)
    } else {
        None
    };
    // Mint the grant from the pre-read snapshot rather than letting `grant` take
    // a fresh one after the read — a replace between the verify above and grant
    // issuance can't desync the WebView bytes from the grant baseline.
    let file_grant = file_grants.grant_with_snapshot(path.clone(), snapshot_before)?;

    Ok(OpenedPdf {
        name: file_name(&path),
        file_grant,
        size_bytes,
        bytes_token,
        threshold_bytes,
    })
}

fn path_ops_root_for_app(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|error| format!("app data dir unavailable: {error}"))?
        .join(path_ops::PATH_OPS_DIR))
}

fn canonical_path_ops_root(path_ops_root: &Path) -> Result<PathBuf, String> {
    let parent = path_ops_root
        .parent()
        .ok_or_else(|| "Path-ops temp root has no parent".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Failed to create app-data folder: {error}"))?;
    engine_sidecar_core::path_ops::ensure_private_dir(path_ops_root)
        .map_err(|error| format!("Failed to prepare path-ops temp root: {error}"))?;
    fs::canonicalize(path_ops_root)
        .map_err(|error| format!("Failed to resolve path-ops temp root: {error}"))
}

fn create_upload_state(
    root: &Path,
    temp_dir: PathBuf,
    sanitized_name: String,
    expected_total: u64,
) -> Result<UploadState, String> {
    let temp_dir = fs::canonicalize(&temp_dir)
        .map_err(|error| format!("Failed to resolve dropped PDF temp folder: {error}"))?;
    if temp_dir.parent() != Some(root) {
        return Err("Dropped PDF temp folder resolved outside the temp root".to_string());
    }

    let file_path = temp_dir.join(&sanitized_name);
    require_pdf_extension(&file_path)?;
    let file = fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&file_path)
        .map_err(|error| {
            format!(
                "Failed to create dropped PDF temp file at {}: {error}",
                file_path.to_string_lossy()
            )
        })?;
    engine_sidecar_core::path_ops::restrict_private_file(&file_path)
        .map_err(|error| format!("Failed to restrict dropped PDF temp file: {error}"))?;
    let file_path = fs::canonicalize(&file_path)
        .map_err(|error| format!("Failed to resolve dropped PDF temp file: {error}"))?;
    if file_path.parent() != Some(temp_dir.as_path()) {
        return Err("Dropped PDF temp file resolved outside its upload folder".to_string());
    }

    Ok(UploadState {
        temp_dir,
        file_path,
        file,
        bytes_written: 0,
        expected_total,
        sanitized_name,
    })
}

fn opened_pdf_for_temp_upload(
    path: &Path,
    root: &Path,
    sanitized_name: &str,
    file_grants: &FileGrants,
) -> Result<OpenedPdf, String> {
    let path = fs::canonicalize(path).map_err(|error| {
        format!(
            "Failed to resolve dropped PDF temp file at {}: {error}",
            path.to_string_lossy()
        )
    })?;
    require_pdf_extension(&path)?;
    if path.parent().and_then(Path::parent) != Some(root) {
        return Err("Dropped PDF temp file resolved outside the temp root".to_string());
    }

    let metadata = fs::metadata(&path).map_err(|error| {
        format!(
            "Failed to stat dropped PDF temp file at {}: {error}",
            path.to_string_lossy()
        )
    })?;
    if !metadata.is_file() {
        return Err("Dropped PDF temp path is not a file".to_string());
    }

    let snapshot = snapshot_file(&path).map_err(|error| {
        format!(
            "Failed to snapshot dropped PDF temp file at {}: {error}",
            path.to_string_lossy()
        )
    })?;
    let file_grant = file_grants.grant_with_snapshot(path, Some(snapshot))?;

    Ok(OpenedPdf {
        name: sanitized_name.to_string(),
        file_grant,
        size_bytes: metadata.len(),
        bytes_token: None,
        threshold_bytes: large_doc_threshold_bytes(),
    })
}

// E2E native-dialog overrides (real-app WebDriver canary).
//
// In every normal build the `e2e-webdriver` feature is OFF and these return
// `None`, so the real native OS picker runs. Under the feature (test builds only,
// never a release — see `[features]` in Cargo.toml) they consult a control file
// so the packaged app can be driven without a native picker while the real
// command bodies (grant creation, file writes, validation) still execute.
#[cfg(feature = "e2e-webdriver")]
fn e2e_dialog_override(slot: &str) -> Option<tauri_plugin_dialog::FilePath> {
    e2e_dialog::path_for(slot)
}
#[cfg(not(feature = "e2e-webdriver"))]
fn e2e_dialog_override(_slot: &str) -> Option<tauri_plugin_dialog::FilePath> {
    None
}

#[cfg(feature = "e2e-webdriver")]
fn e2e_dialog_override_many(slot: &str) -> Option<Vec<tauri_plugin_dialog::FilePath>> {
    e2e_dialog::paths_for(slot)
}
#[cfg(not(feature = "e2e-webdriver"))]
fn e2e_dialog_override_many(_slot: &str) -> Option<Vec<tauri_plugin_dialog::FilePath>> {
    None
}

// Dialog commands are `async` on purpose: Tauri runs synchronous commands on the
// main thread, and `blocking_pick_*` schedules the native panel onto the main
// thread and blocks the caller until it answers. Called from the main thread that
// deadlocks — on macOS the panel appears but never populates. `async` moves the
// command onto the async runtime, so the panel gets the main thread it needs.
#[tauri::command]
async fn open_pdf_dialog(
    app: tauri::AppHandle,
    pending_pdf_bytes: tauri::State<'_, PendingPdfBytes>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<OpenedPdf>, String> {
    let picked = match e2e_dialog_override("open_pdf_dialog") {
        Some(path) => Some(path),
        None => app
            .dialog()
            .file()
            .add_filter("PDF", &["pdf"])
            .blocking_pick_file(),
    };
    let Some(path) = picked else {
        return Ok(None);
    };

    let path = path.into_path().map_err(|error| error.to_string())?;
    Ok(Some(opened_pdf_for_path(
        path,
        pending_pdf_bytes.inner(),
        file_grants.inner(),
    )?))
}

#[tauri::command]
fn take_startup_pdf(
    startup_pdf: tauri::State<'_, StartupPdf>,
) -> Result<Option<OpenedPdf>, String> {
    startup_pdf.take()
}

#[tauri::command]
async fn open_pdf_in_new_window_dialog(app: tauri::AppHandle) -> Result<bool, String> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("PDF", &["pdf"])
        .blocking_pick_file()
    else {
        return Ok(false);
    };

    let path = path.into_path().map_err(|error| error.to_string())?;
    open_in_new_window_path(&path)?;
    Ok(true)
}

#[tauri::command]
fn open_in_new_window(
    file_grant: String,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<(), String> {
    let path = file_grants.resolve(&file_grant)?;
    open_in_new_window_path(&path)
}

/// Multi-select picker for add-file flows (Organize adds, Binder exhibits,
/// pages-tab insert, package workspaces). Never reads bytes eagerly — below
/// the threshold the UI fetches the whole file with one ranged read
/// (`read_pdf_range(grant, 0, sizeBytes)`), above it the descriptors feed
/// the path-op pipeline [R5-1][R7-2].
#[tauri::command]
async fn pick_pdfs_for_add(
    app: tauri::AppHandle,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<PickedPdfs>, String> {
    let picked = match e2e_dialog_override_many("pick_pdfs_for_add") {
        Some(paths) => Some(paths),
        None => app
            .dialog()
            .file()
            .add_filter("PDF or Word", &["pdf", "docx"])
            .blocking_pick_files(),
    };
    let Some(paths) = picked else {
        return Ok(None);
    };

    let threshold_bytes = large_doc_threshold_bytes();
    let mut files = Vec::with_capacity(paths.len());
    let mut skipped = Vec::new();

    for path in paths {
        // Per-file failures skip that file only: one path that vanished or
        // can't be statted must not reject the rest of the batch.
        let display_name = path.to_string();
        let path = match path.into_path() {
            Ok(path) => path,
            Err(error) => {
                skipped.push(SkippedPick {
                    name: display_name,
                    message: error.to_string(),
                });
                continue;
            }
        };
        let name = file_name(&path);
        if let Err(message) = require_pdf_or_docx_extension(&path) {
            skipped.push(SkippedPick { name, message });
            continue;
        }
        let size_bytes = match fs::metadata(&path) {
            Ok(metadata) => metadata.len(),
            Err(_) => {
                skipped.push(SkippedPick {
                    name,
                    message: READ_PDF_ERROR.to_string(),
                });
                continue;
            }
        };
        let source = picked_add_source(&path);
        let markup_scan =
            matches!(source, PickedAddSource::Docx).then(|| docx_scan::scan_docx_markup(&path));
        let grant = match file_grants.grant(path.clone()) {
            Ok(grant) => grant,
            Err(message) => {
                skipped.push(SkippedPick { name, message });
                continue;
            }
        };
        files.push(PickedPdf {
            grant,
            name,
            size_bytes,
            source,
            markup_scan,
            converted_from_grant: None,
        });
    }

    Ok(Some(PickedPdfs {
        files,
        threshold_bytes,
        skipped,
    }))
}

/// Stage 1 of folder add: pick a folder and scan it, issuing NO grants.
///
/// The scan walks the folder on the blocking pool and returns counts plus a
/// token. Nothing the WebView can read a file with is created here, so a user
/// who cancels the confirm dialog has handed the renderer exactly nothing.
/// Stage 2 (`claim_folder_scan`) mints grants for the confirmed scope only.
#[tauri::command]
async fn scan_folder_for_add(
    app: tauri::AppHandle,
    folder_scans: tauri::State<'_, FolderScans>,
) -> Result<Option<FolderScanSummary>, String> {
    let picked = match e2e_dialog_override("scan_folder_for_add") {
        Some(path) => Some(path),
        None => app.dialog().file().blocking_pick_folder(),
    };
    let Some(path) = picked else {
        return Ok(None);
    };

    let root = path.into_path().map_err(|error| error.to_string())?;
    let (folder_name, canonical_root, outcome) =
        on_command_blocking_pool(move || scan_folder_tree(&root)).await?;

    Ok(Some(folder_scans.insert(
        folder_name,
        canonical_root,
        outcome,
    )?))
}

/// Everything the scan stage does once a folder is picked, split out of the
/// command so tests can drive the whole stage without a dialog.
///
/// Note the signature: it has no access to `FileGrants` at all, which is how
/// the "a scan issues no grants" promise is kept structurally rather than by
/// discipline.
fn scan_folder_tree(root: &Path) -> Result<(String, PathBuf, FolderWalkOutcome), String> {
    // Canonicalize once, at scan time, while the folder is presumably
    // still what the user picked. This is the containment root every
    // claimed file gets checked against later -- see `claim_folder_scan`.
    let canonical_root = fs::canonicalize(root)
        .map_err(|_| "That folder could not be read. Choose it again.".to_string())?;
    let (folder_name, outcome) = walk_folder_for_pdfs(root);
    Ok((folder_name, canonical_root, outcome))
}

/// Stage 2 of folder add: mint grants for the confirmed scope of a scan.
///
/// Returns the same shape as `pick_pdfs_for_add`, so the UI's existing add
/// plumbing (threshold echo, per-file skip reporting) consumes it unchanged.
/// The token is consumed either way — a claim is one-shot.
#[tauri::command]
async fn claim_folder_scan(
    token: String,
    include_subfolders: bool,
    folder_scans: tauri::State<'_, FolderScans>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<PickedPdfs, String> {
    let scan = folder_scans.take(&token)?;
    Ok(claim_scanned_pdfs(
        scan,
        include_subfolders,
        file_grants.inner(),
    ))
}

/// The grant-minting half of the folder add, split out of the command so tests
/// can drive it directly. This is the only place a folder add turns scanned
/// paths into file grants, and it mints one only for a file that is both in
/// the scope the user confirmed and still contained by the scanned root.
fn claim_scanned_pdfs(
    scan: FolderScan,
    include_subfolders: bool,
    file_grants: &FileGrants,
) -> PickedPdfs {
    let threshold_bytes = large_doc_threshold_bytes();
    let mut files = Vec::new();
    let mut skipped = Vec::new();

    for scanned in scan.files {
        if scanned.in_subfolder && !include_subfolders {
            continue;
        }

        // Per-file failures skip that file only, exactly as the multi-select
        // picker does: a file deleted between scan and confirm must not reject
        // the rest of the folder. `revalidate_scanned_pdf_for_claim` folds in
        // the TOCTOU re-check: a grant here is authority to read a path the
        // user approved by *scope* (the scanned folder) at scan time, not by
        // this specific path, so the claim must not trust the scan blindly if
        // something changed underneath it before the confirm.
        let name = file_name(&scanned.path);
        let size_bytes = match revalidate_scanned_pdf_for_claim(&scanned.path, &scan.canonical_root)
        {
            Ok(size_bytes) => size_bytes,
            Err(message) => {
                skipped.push(SkippedPick { name, message });
                continue;
            }
        };
        let grant = match file_grants.grant(scanned.path.clone()) {
            Ok(grant) => grant,
            Err(message) => {
                skipped.push(SkippedPick { name, message });
                continue;
            }
        };
        files.push(PickedPdf {
            grant,
            name,
            size_bytes,
            source: PickedAddSource::Pdf,
            markup_scan: None,
            converted_from_grant: None,
        });
    }

    PickedPdfs {
        files,
        threshold_bytes,
        skipped,
    }
}

/// Re-checks one scanned file immediately before it's granted, against the
/// folder root canonicalized at scan time. A grant issued from a stale scan
/// is authority the user approved by *scope* -- "everything under this
/// folder" -- not by this specific path, so the claim must not trust that
/// the scan is still an honest description of the filesystem.
///
/// Catches two TOCTOU windows between scan and claim:
/// - the file itself was swapped for a symlink: `symlink_metadata` never
///   follows the final path component, so a leaf-level swap shows up
///   directly as a link (or a non-regular-file) here;
/// - an *ancestor* directory was swapped for a symlink that resolves outside
///   the scanned folder: `symlink_metadata` alone would silently follow
///   that, since ancestor components are always resolved to locate the file
///   at all. Canonicalizing resolves every symlink in the path, so checking
///   containment against `canonical_root` catches it.
///
/// Returns the file's byte length on success. On failure, returns a
/// plain-language reason for the caller to report as a per-file skip --
/// never as an error for the whole claim, matching every other per-file
/// failure path in `claim_folder_scan`.
fn revalidate_scanned_pdf_for_claim(path: &Path, canonical_root: &Path) -> Result<u64, String> {
    let metadata = fs::symlink_metadata(path).map_err(|_| READ_PDF_ERROR.to_string())?;

    if is_link_entry(&metadata) || !metadata.is_file() {
        return Err(FOLDER_SCAN_CLAIM_UNSAFE_ERROR.to_string());
    }

    let canonical_path = fs::canonicalize(path).map_err(|_| READ_PDF_ERROR.to_string())?;

    if !canonical_path.starts_with(canonical_root) {
        return Err(FOLDER_SCAN_CLAIM_UNSAFE_ERROR.to_string());
    }

    // Already confirmed above to be a non-link regular file's own stat --
    // safe to read its length directly instead of stat'ing again (which
    // would only reopen the exact race this function exists to close).
    Ok(metadata.len())
}

impl FolderScans {
    /// Store a walk result and return its summary. Evicts the oldest scan when
    /// the outstanding-scan cap is already met.
    fn insert(
        &self,
        folder_name: String,
        canonical_root: PathBuf,
        outcome: FolderWalkOutcome,
    ) -> Result<FolderScanSummary, String> {
        let token = Uuid::new_v4().to_string();
        let top_level_pdfs = outcome
            .files
            .iter()
            .filter(|file| !file.in_subfolder)
            .count();
        let summary = FolderScanSummary {
            token: token.clone(),
            folder_name,
            total_pdfs: outcome.files.len(),
            top_level_pdfs,
            subfolder_pdfs: outcome.files.len() - top_level_pdfs,
            skipped_non_pdf: outcome.skipped_non_pdf,
            skipped_hidden: outcome.skipped_hidden,
            skipped_links: outcome.skipped_links,
            permission_failures: outcome.permission_failures,
            permission_failure_examples: outcome.permission_failure_examples,
            truncated: outcome.truncated,
        };

        let mut scans = self.scans.lock().map_err(|_| "Folder scan lock poisoned")?;
        while scans.len() >= MAX_OUTSTANDING_FOLDER_SCANS {
            scans.pop_front();
        }
        scans.push_back((
            token,
            FolderScan {
                files: outcome.files,
                canonical_root,
            },
        ));

        Ok(summary)
    }

    /// Remove and return a scan. The entry is gone whatever the caller does
    /// with it, so a claim can never be replayed.
    fn take(&self, token: &str) -> Result<FolderScan, String> {
        let mut scans = self.scans.lock().map_err(|_| "Folder scan lock poisoned")?;
        let index = scans
            .iter()
            .position(|(candidate, _)| candidate == token)
            .ok_or_else(|| "That folder scan has expired. Choose the folder again.".to_string())?;

        scans
            .remove(index)
            .map(|(_, scan)| scan)
            .ok_or_else(|| "That folder scan has expired. Choose the folder again.".to_string())
    }
}

/// Recursively collects `.pdf` files under `root`.
///
/// Policy, in precedence order per directory entry:
/// 1. Hidden entries (dot-prefixed, or the Windows hidden attribute) are
///    skipped; hidden folders are not descended into.
/// 2. Symlinks and Windows reparse points are never followed — a linked folder
///    is not walked (which is how a scan avoids cycles and escaping the chosen
///    folder entirely) and is counted in `skipped_links`.
/// 3. Directories are walked; files ending in `.pdf` are collected; everything
///    else counts as `skipped_non_pdf`.
/// 4. Anything that fails to stat or list counts as a permission failure with
///    its name kept as an example, never as a hard error — one unreadable
///    subfolder must not fail the whole scan.
///
/// Traversal visits each directory's entries in name order and results are
/// sorted by case-insensitively normalized relative path (original path as
/// tiebreak), so both the collected set under truncation and the final order
/// are deterministic.
fn walk_folder_for_pdfs(root: &Path) -> (String, FolderWalkOutcome) {
    let mut outcome = FolderWalkOutcome::default();
    let mut stack = vec![root.to_path_buf()];

    'walk: while let Some(directory) = stack.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => {
                record_scan_failure(&mut outcome, &directory);
                continue;
            }
        };

        let mut names: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => names.push(entry.path()),
                Err(_) => record_scan_failure(&mut outcome, &directory),
            }
        }
        // Sort each directory level so truncation keeps the same files run to run.
        names.sort_by(|left, right| {
            let left_name = file_name(left).to_lowercase();
            let right_name = file_name(right).to_lowercase();
            left_name.cmp(&right_name).then_with(|| left.cmp(right))
        });

        let mut child_directories: Vec<PathBuf> = Vec::new();
        for path in names {
            // `symlink_metadata` never follows, so a linked folder is judged as
            // a link rather than as the directory it points at.
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => {
                    record_scan_failure(&mut outcome, &path);
                    continue;
                }
            };

            if is_hidden_entry(&path, &metadata) {
                outcome.skipped_hidden += 1;
                continue;
            }
            if is_link_entry(&metadata) {
                outcome.skipped_links += 1;
                continue;
            }
            if metadata.is_dir() {
                child_directories.push(path);
                continue;
            }
            if !is_pdf_path(&path) {
                outcome.skipped_non_pdf += 1;
                continue;
            }

            if outcome.files.len() >= MAX_FOLDER_SCAN_PDFS {
                outcome.truncated = true;
                break 'walk;
            }
            let relative = relative_scan_path(root, &path);
            outcome.files.push(ScannedPdf {
                path,
                relative,
                in_subfolder: directory != root,
            });
        }

        // Pushed in reverse so the stack pops them in name order.
        child_directories.reverse();
        stack.extend(child_directories);
    }

    outcome.files.sort_by(|left, right| {
        left.relative
            .to_lowercase()
            .cmp(&right.relative.to_lowercase())
            .then_with(|| left.path.cmp(&right.path))
    });

    (file_name(root), outcome)
}

fn record_scan_failure(outcome: &mut FolderWalkOutcome, path: &Path) {
    outcome.permission_failures += 1;
    if outcome.permission_failure_examples.len() < MAX_PERMISSION_FAILURE_EXAMPLES {
        outcome.permission_failure_examples.push(file_name(path));
    }
}

/// `/`-joined path relative to the scanned root; falls back to the file name
/// when the path is somehow not under the root (it always is in practice).
fn relative_scan_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|relative| {
            relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_else(|_| file_name(path))
}

/// Dot-prefixed on every platform; additionally the Windows hidden attribute,
/// which is how Windows actually marks hidden files (they are rarely dotted).
fn is_hidden_entry(path: &Path, metadata: &fs::Metadata) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
        || has_hidden_attribute(metadata)
}

#[cfg(windows)]
fn has_hidden_attribute(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
    metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(not(windows))]
fn has_hidden_attribute(_metadata: &fs::Metadata) -> bool {
    false
}

/// A symlink or (on Windows) any reparse point — junctions and mount points
/// included, which `is_symlink` alone does not reliably cover.
fn is_link_entry(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink() || is_reparse_point(metadata)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

#[tauri::command]
async fn pick_pdf_for_word(
    app: tauri::AppHandle,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<PickedPdfForWord>, String> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("PDF", &["pdf"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };

    let path = path.into_path().map_err(|error| error.to_string())?;
    require_pdf_extension(&path)?;
    let size_bytes = fs::metadata(&path)
        .map_err(|_| READ_PDF_ERROR.to_string())?
        .len();

    Ok(Some(PickedPdfForWord {
        grant: file_grants.grant(path.clone())?,
        name: file_name(&path),
        size_bytes,
    }))
}

#[tauri::command]
async fn pick_docx_for_import(
    app: tauri::AppHandle,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<PickedDocxForImport>, String> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Word Document", &["docx"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };

    let path = path.into_path().map_err(|error| error.to_string())?;
    require_docx_extension(&path)?;
    let size_bytes = fs::metadata(&path)
        .map_err(|_| READ_PDF_ERROR.to_string())?
        .len();
    let markup_scan = docx_scan::scan_docx_markup(&path);

    Ok(Some(PickedDocxForImport {
        grant: file_grants.grant(path.clone())?,
        name: file_name(&path),
        size_bytes,
        markup_scan,
    }))
}

#[tauri::command]
async fn convert_docx_for_add(
    app: tauri::AppHandle,
    _file_grants: tauri::State<'_, FileGrants>,
    files: Vec<DocxAddInput>,
    markup: core_word::MarkupMode,
) -> Result<DocxAddBatchResult, engine_sidecar_core::path_ops::PathOpError> {
    #[cfg(target_os = "macos")]
    {
        // This runs in the signed RaioPDF process before the batch worker
        // owns its conversion deadline. A first-use TCC prompt can therefore
        // wait for an explicit user response without looking like a Word
        // conversion timeout.
        word::require_macos_word_automation_before_conversion()?;
        // Keep the entire import in one blocking job: the core session holds
        // Word's single-flight lock and reuses its one Word launch for every
        // file, while events remain per-file just as they are on Windows.
        let app = app.clone();
        on_command_blocking_pool(move || {
            convert_docx_for_add_macos_batch(app, files, markup).map_err(|error| error.message)
        })
        .await
        .map_err(|message| engine_sidecar_core::path_ops::PathOpError {
            code: engine_sidecar_core::path_ops::ERR_OP_FAILED,
            message,
        })
    }

    #[cfg(not(target_os = "macos"))]
    {
        let total = files.len();
        let mut converted = Vec::with_capacity(total);
        let mut errors = Vec::new();

        for (zero_index, file) in files.into_iter().enumerate() {
            let index = zero_index + 1;
            let _ = app.emit(
                DOCX_CONVERT_PROGRESS_EVENT,
                DocxConvertProgressPayload {
                    index,
                    total,
                    file: file.name.clone(),
                    // Do not promise a fresh Word launch. A Word instance can
                    // already be open, and macOS batches deliberately reuse
                    // one RaioPDF session for all of their files.
                    phase: DOCX_CONVERT_PREPARING_PHASE.to_string(),
                },
            );

            let input = match _file_grants.resolve(&file.grant) {
                Ok(input) => input,
                Err(message) => {
                    let error = DocxAddError {
                        grant: file.grant,
                        name: file.name,
                        code: "INVALID_INPUT".to_string(),
                        message,
                    };
                    emit_docx_done_error(&app, index, total, &error);
                    errors.push(error);
                    continue;
                }
            };

            let _ = app.emit(
                DOCX_CONVERT_PROGRESS_EVENT,
                DocxConvertProgressPayload {
                    index,
                    total,
                    file: file.name.clone(),
                    phase: "converting".to_string(),
                },
            );

            match convert_one_docx_for_add(&app, _file_grants.inner(), &input, &file.name, markup)
                .await
            {
                Ok(output) => {
                    let _ = app.emit(
                        DOCX_CONVERT_FILE_DONE_EVENT,
                        DocxConvertDonePayload {
                            index,
                            total,
                            file: file.name,
                            status: "ok".to_string(),
                            grant: Some(output.grant.clone()),
                            name: Some(output.name.clone()),
                            page_count: Some(output.page_count),
                            error: None,
                        },
                    );
                    converted.push(PickedPdf {
                        grant: output.grant,
                        name: output.name,
                        size_bytes: output.size_bytes,
                        source: PickedAddSource::Pdf,
                        markup_scan: None,
                        converted_from_grant: Some(file.grant),
                    });
                }
                Err(error) => {
                    let error = DocxAddError {
                        grant: file.grant,
                        name: file.name,
                        code: error.code.to_string(),
                        message: error.message,
                    };
                    emit_docx_done_error(&app, index, total, &error);
                    errors.push(error);
                }
            }
        }

        Ok(DocxAddBatchResult {
            files: converted,
            errors,
        })
    }
}

/// macOS Word uses one shared visible process. Keep its core session alive for
/// the full import, but deliberately retain the normal per-file progress,
/// grant validation, output grants, and error reporting contract.
#[cfg(target_os = "macos")]
fn convert_docx_for_add_macos_batch(
    app: tauri::AppHandle,
    files: Vec<DocxAddInput>,
    markup: core_word::MarkupMode,
) -> Result<DocxAddBatchResult, engine_sidecar_core::path_ops::PathOpError> {
    let total = files.len();
    let toolchain = path_ops::discover_toolchain(&app);
    let file_grants = app.state::<FileGrants>();
    let (mut session, session_start_error) = match core_word::MacosWordConversionSession::begin() {
        Ok(session) => (Some(session), None),
        Err(error) => (None, Some(error)),
    };
    let mut converted = Vec::with_capacity(total);
    let mut errors = Vec::new();

    // A poisoned automation lock is still reported for every selected file
    // instead of collapsing the whole batch into one IPC-level error.

    for (zero_index, file) in files.into_iter().enumerate() {
        let index = zero_index + 1;
        let _ = app.emit(
            DOCX_CONVERT_PROGRESS_EVENT,
            DocxConvertProgressPayload {
                index,
                total,
                file: file.name.clone(),
                // The UI must not claim Word is starting here. The macOS
                // session may be reusing an already-running Word process.
                phase: DOCX_CONVERT_PREPARING_PHASE.to_string(),
            },
        );

        let input = match file_grants.resolve(&file.grant) {
            Ok(input) => input,
            Err(message) => {
                let error = DocxAddError {
                    grant: file.grant,
                    name: file.name,
                    code: "INVALID_INPUT".to_string(),
                    message,
                };
                emit_docx_done_error(&app, index, total, &error);
                errors.push(error);
                continue;
            }
        };

        let _ = app.emit(
            DOCX_CONVERT_PROGRESS_EVENT,
            DocxConvertProgressPayload {
                index,
                total,
                file: file.name.clone(),
                phase: "converting".to_string(),
            },
        );

        let result = match session.as_mut() {
            Some(session) => convert_one_docx_for_add_with_macos_session(
                &app,
                file_grants.inner(),
                &toolchain,
                session,
                &input,
                &file.name,
                markup,
            ),
            None => Err(session_start_error.clone().expect("session start error")),
        };

        match result {
            Ok(output) => {
                let _ = app.emit(
                    DOCX_CONVERT_FILE_DONE_EVENT,
                    DocxConvertDonePayload {
                        index,
                        total,
                        file: file.name,
                        status: "ok".to_string(),
                        grant: Some(output.grant.clone()),
                        name: Some(output.name.clone()),
                        page_count: Some(output.page_count),
                        error: None,
                    },
                );
                converted.push(PickedPdf {
                    grant: output.grant,
                    name: output.name,
                    size_bytes: output.size_bytes,
                    source: PickedAddSource::Pdf,
                    markup_scan: None,
                    converted_from_grant: Some(file.grant),
                });
            }
            Err(error) => {
                let error = DocxAddError {
                    grant: file.grant,
                    name: file.name,
                    code: error.code.to_string(),
                    message: error.message,
                };
                emit_docx_done_error(&app, index, total, &error);
                errors.push(error);
            }
        }
    }

    if let Some(session) = session {
        session.finish();
    }

    Ok(DocxAddBatchResult {
        files: converted,
        errors,
    })
}

/// Ranged read for the streamed viewer. Raw binary response; bounds are
/// end-exclusive and validated against the grant-time snapshot (see
/// `range_read.rs` for the contract).
#[tauri::command]
async fn read_pdf_range(
    grant: String,
    offset: u64,
    length: u64,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<tauri::ipc::Response, RangeReadError> {
    let entry = file_grants
        .resolve_entry(&grant)
        .map_err(|_| RangeReadError::grant_not_found())?;
    let snapshot = entry
        .snapshot
        .ok_or_else(RangeReadError::grant_without_snapshot)?;
    let cap = range_call_cap_bytes(large_doc_threshold_bytes());

    // The read runs on the blocking pool: a cold multi-MB chunk from a slow
    // (network/USB) volume takes long enough to stutter the UI thread.
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        read_file_range(&entry.path, &snapshot, offset, length, cap)
    })
    .await
    .map_err(|_| RangeReadError::worker_failed())??;

    Ok(tauri::ipc::Response::new(bytes))
}

/// Sync `#[tauri::command]`s execute on the main/UI thread, so commands that
/// copy, write, or read whole documents must be `async` and push the blocking
/// work here — the same pattern as `path_ops::on_blocking_pool` and mcp.rs's
/// `run_one_shot_on_blocking_pool`. Opening a dialog from this pool is safe:
/// the dialog plugin internally dispatches dialog creation to the main thread
/// and only parks the calling thread while the user decides.
async fn on_command_blocking_pool<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("RaioPDF's background task failed: {error}"))?
}

/// Save As for streamed documents: a shell-side file copy by grant — the
/// bytes never cross into the WebView. The copy is refused if the source
/// drifted from its open-time snapshot (a changed file must be reopened,
/// not silently propagated).
#[tauri::command]
async fn save_pdf_copy_dialog(
    app: tauri::AppHandle,
    source_grant: String,
    suggested_name: String,
    excluded_source_grants: Option<Vec<String>>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<SavedPdf>, String> {
    let entry = file_grants.resolve_entry(&source_grant)?;
    let excluded_sources = excluded_source_grants
        .unwrap_or_default()
        .iter()
        .map(|grant| file_grants.resolve_entry(grant).map(|entry| entry.path))
        .collect::<Result<Vec<_>, _>>()?;
    // Fail fast on drift before the user is asked to pick a destination.
    ensure_grant_file_unchanged(&entry)?;

    let suggested_name = ensure_pdf_extension(&suggested_name);
    // Dialog + whole-file copy both block: the dialog for as long as the user
    // keeps it open, the copy (io::copy + sync_all) for as long as a streamed
    // multi-GB document takes — neither may run on the UI thread.
    let destination = on_command_blocking_pool(move || {
        let Some(destination) = app
            .dialog()
            .file()
            .add_filter("PDF", &["pdf"])
            .set_file_name(suggested_name)
            .blocking_save_file()
        else {
            return Ok(None);
        };

        let destination = destination.into_path().map_err(|error| error.to_string())?;

        refuse_excluded_save_destination(&excluded_sources, &destination)?;

        // Copying a file onto itself truncates the source to zero bytes before
        // the copy begins (fs::copy opens the destination with truncation), which
        // would destroy the user's original. A streamed document is clean by
        // construction, so "save over the original" is already satisfied — treat
        // it as a successful no-op (Codex review, PR #124).
        if is_same_file(&entry.path, &destination) {
            ensure_grant_file_unchanged(&entry)?;
            return Ok(Some(destination));
        }

        atomic_copy_grant_if_unchanged(&entry, &destination)?;
        Ok(Some(destination))
    })
    .await?;

    let Some(destination) = destination else {
        return Ok(None);
    };
    Ok(Some(saved_pdf(&destination, file_grants.inner())?))
}

#[tauri::command]
async fn pick_output_directory(
    app: tauri::AppHandle,
    directory_grants: tauri::State<'_, DirectoryGrants>,
) -> Result<Option<PickedDirectory>, String> {
    let picked = match e2e_dialog_override("pick_output_directory") {
        Some(path) => Some(path),
        None => app.dialog().file().blocking_pick_folder(),
    };
    let Some(path) = picked else {
        return Ok(None);
    };

    let path = path.into_path().map_err(|error| error.to_string())?;
    let path = validate_output_directory(&path)?;
    let display_path = path
        .clone()
        .into_os_string()
        .into_string()
        .map_err(|_| "Selected folder path is not valid UTF-8".to_string())?;
    let grant = directory_grants.grant(path)?;

    Ok(Some(PickedDirectory {
        grant,
        path: display_path,
    }))
}

#[tauri::command]
async fn save_pdf_into_dir(
    request: tauri::ipc::Request<'_>,
    directory_grants: tauri::State<'_, DirectoryGrants>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<SavedPdf, String> {
    let directory_grant = required_header(&request, HEADER_DIRECTORY_GRANT)?;
    let file_name = required_header(&request, HEADER_FILE_NAME)?;
    let directory = directory_grants.resolve(&directory_grant)?;
    let bytes = raw_pdf_bytes(&request)?.into_owned();
    let path = on_command_blocking_pool(move || {
        let directory = validate_output_directory(&directory)?;
        write_pdf_bytes_into_directory(&directory, &file_name, &bytes)
    })
    .await?;

    saved_pdf(&path, file_grants.inner())
}

#[tauri::command]
async fn save_pdf_copy_into_dir(
    source_grant: String,
    directory_grant: String,
    file_name: String,
    directory_grants: tauri::State<'_, DirectoryGrants>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<SavedPdf, String> {
    let entry = file_grants.resolve_entry(&source_grant)?;
    let directory = directory_grants.resolve(&directory_grant)?;
    let path = on_command_blocking_pool(move || {
        let directory = validate_output_directory(&directory)?;
        copy_pdf_grant_into_directory(&entry, &directory, &file_name)
    })
    .await?;

    saved_pdf(&path, file_grants.inner())
}

/// True when both paths refer to the same on-disk file. Canonicalization
/// resolves case/short-name/symlink differences; when the destination does
/// not exist yet (the common Save As case) the paths cannot be the same file.
fn is_same_file(source: &Path, destination: &Path) -> bool {
    match (fs::canonicalize(source), fs::canonicalize(destination)) {
        (Ok(source), Ok(destination)) => source == destination,
        _ => false,
    }
}

fn refuse_excluded_save_destination(
    excluded_sources: &[PathBuf],
    destination: &Path,
) -> Result<(), String> {
    if excluded_sources
        .iter()
        .any(|source| is_same_file(source, destination))
    {
        return Err(
            "Choose a new file name. The protected source PDF cannot be replaced.".to_string(),
        );
    }
    Ok(())
}

#[tauri::command]
async fn read_opened_pdf_bytes(
    token: String,
    pending_pdf_bytes: tauri::State<'_, PendingPdfBytes>,
) -> Result<tauri::ipc::Response, String> {
    // No file IO here (the bytes were staged at open time), but handing tens
    // of MB across the IPC boundary is heavy enough that the command runs as
    // an async task instead of on the main/UI thread.
    Ok(tauri::ipc::Response::new(pending_pdf_bytes.remove(&token)?))
}

#[tauri::command]
fn dropped_pdf_begin(
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
    dropped_uploads: tauri::State<'_, DroppedUploads>,
) -> Result<String, String> {
    let expected_total = required_u64_header(&request, HEADER_DROPPED_PDF_SIZE)?;
    let file_name = required_header(&request, HEADER_FILE_NAME)?;
    let root = path_ops_root_for_app(&app)?;

    dropped_uploads.begin_upload(&root, expected_total, &file_name)
}

#[tauri::command]
fn dropped_pdf_append(
    request: tauri::ipc::Request<'_>,
    dropped_uploads: tauri::State<'_, DroppedUploads>,
) -> Result<(), String> {
    let token = required_header(&request, HEADER_DROPPED_PDF_TOKEN)?;
    let bytes = raw_pdf_bytes(&request)?;

    dropped_uploads.append_upload(&token, &bytes)
}

#[tauri::command]
async fn dropped_pdf_finish(
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<OpenedPdf, String> {
    let token = required_header(&request, HEADER_DROPPED_PDF_TOKEN)?;
    let root = path_ops_root_for_app(&app)?;

    // finish_upload flushes + fsyncs the staged file — up to 2 GB of dropped
    // PDF — so it must not run on the UI thread. State is re-resolved from
    // the app handle inside the worker (`State` can't cross into a 'static
    // closure).
    on_command_blocking_pool(move || {
        let dropped_uploads = app.state::<DroppedUploads>();
        let file_grants = app.state::<FileGrants>();
        dropped_uploads.finish_upload(&token, &root, file_grants.inner())
    })
    .await
}

#[tauri::command]
fn dropped_pdf_abort(
    request: tauri::ipc::Request<'_>,
    dropped_uploads: tauri::State<'_, DroppedUploads>,
) -> Result<(), String> {
    let token = required_header(&request, HEADER_DROPPED_PDF_TOKEN)?;

    dropped_uploads.abort_upload(&token)
}

#[tauri::command]
async fn save_pdf_dialog(
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<SavedPdf>, String> {
    let suggested_name = required_header(&request, HEADER_SUGGESTED_NAME)?;
    let excluded_source_grants = optional_header(&request, HEADER_EXCLUDED_FILE_GRANTS)?
        .map(|value| {
            serde_json::from_str::<Vec<String>>(&value)
                .map_err(|_| format!("Invalid {HEADER_EXCLUDED_FILE_GRANTS} header"))
        })
        .transpose()?
        .unwrap_or_default();
    let excluded_sources = excluded_source_grants
        .iter()
        .map(|grant| file_grants.resolve_entry(grant).map(|entry| entry.path))
        .collect::<Result<Vec<_>, _>>()?;
    let suggested_name = ensure_pdf_extension(&suggested_name);
    let bytes = raw_pdf_bytes(&request)?.into_owned();
    let path = on_command_blocking_pool(move || {
        let picked = match e2e_dialog_override("save_pdf_dialog") {
            Some(path) => Some(path),
            None => app
                .dialog()
                .file()
                .add_filter("PDF", &["pdf"])
                .set_file_name(suggested_name)
                .blocking_save_file(),
        };
        let Some(path) = picked else {
            return Ok(None);
        };

        let path = path.into_path().map_err(|error| error.to_string())?;
        refuse_excluded_save_destination(&excluded_sources, &path)?;
        write_pdf_bytes_atomic(&path, &bytes)?;
        Ok(Some(path))
    })
    .await?;

    let Some(path) = path else {
        return Ok(None);
    };
    Ok(Some(saved_pdf(&path, file_grants.inner())?))
}

#[tauri::command]
async fn save_docx_dialog(
    app: tauri::AppHandle,
    source_grant: String,
    suggested_name: String,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<Option<SavedDocx>, String> {
    let entry = file_grants.resolve_entry(&source_grant)?;
    ensure_docx_source(&entry.path)?;
    let suggested_name = ensure_docx_extension(&suggested_name);
    let destination = on_command_blocking_pool(move || {
        let Some(destination) = app
            .dialog()
            .file()
            .add_filter("Word Document", &["docx"])
            .set_file_name(suggested_name)
            .blocking_save_file()
        else {
            return Ok(None);
        };

        let destination = destination.into_path().map_err(|error| error.to_string())?;
        if is_same_file(&entry.path, &destination) {
            ensure_grant_file_unchanged(&entry)?;
            return Ok(Some(destination));
        }

        atomic_copy_docx_grant_if_unchanged(&entry, &destination)?;
        Ok(Some(destination))
    })
    .await?;

    let Some(destination) = destination else {
        return Ok(None);
    };
    Ok(Some(saved_docx(&destination, file_grants.inner())?))
}

#[tauri::command]
async fn save_pdf_to_path(
    request: tauri::ipc::Request<'_>,
    file_grants: tauri::State<'_, FileGrants>,
) -> Result<SavedPdf, String> {
    let file_grant = required_header(&request, HEADER_FILE_GRANT)?;
    let entry = file_grants.resolve_entry(&file_grant)?;
    let bytes = raw_pdf_bytes(&request)?.into_owned();
    let write_entry = entry.clone();
    on_command_blocking_pool(move || write_pdf_bytes_atomic_if_unchanged(&write_entry, &bytes))
        .await?;

    saved_pdf(&entry.path, file_grants.inner())
}

#[tauri::command]
fn open_source_licenses(app: tauri::AppHandle) -> Result<(), String> {
    let notices = app
        .path()
        .resource_dir()
        .map_err(|error| format!("Could not resolve resource directory: {error}"))?
        .join("payload")
        .join("legal")
        .join("THIRD-PARTY-NOTICES.txt");

    if !notices.is_file() {
        return Err(format!(
            "Open source notices are missing from the bundled payload: {}",
            notices.display()
        ));
    }

    app.opener()
        .open_path(notices.to_string_lossy().into_owned(), None::<String>)
        .map_err(|error| format!("Could not open open-source notices: {error}"))
}

fn raw_pdf_bytes<'a>(request: &'a tauri::ipc::Request<'_>) -> Result<Cow<'a, [u8]>, String> {
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => Ok(Cow::Borrowed(bytes.as_slice())),
        // Tauri downgrades the binary IPC channel to `postMessage` when the raw
        // custom-protocol fetch is blocked (e.g. the WebView CSP does not allow
        // `http://ipc.localhost`), serializing the bytes as a JSON number array.
        // Accept that fallback shape so a save survives the downgrade instead of
        // failing after the Save dialog. The tauri.conf.json CSP entry keeps the
        // fast raw path available; this is belt-and-braces for the fallback.
        tauri::ipc::InvokeBody::Json(value) => Ok(Cow::Owned(json_pdf_bytes(value)?)),
        #[allow(unreachable_patterns)]
        _ => Err("Expected raw PDF bytes".to_string()),
    }
}

/// Decode a JSON number array (the `postMessage` IPC fallback shape) into raw
/// bytes. Every element must be an integer in `0..=255`.
fn json_pdf_bytes(value: &serde_json::Value) -> Result<Vec<u8>, String> {
    let array = value
        .as_array()
        .ok_or_else(|| "Expected raw PDF bytes".to_string())?;
    array
        .iter()
        .map(|entry| {
            entry
                .as_u64()
                .filter(|byte| *byte <= u8::MAX as u64)
                .map(|byte| byte as u8)
                .ok_or_else(|| "Expected raw PDF bytes".to_string())
        })
        .collect()
}

fn required_header(request: &tauri::ipc::Request<'_>, name: &str) -> Result<String, String> {
    let value = request
        .headers()
        .get(name)
        .ok_or_else(|| format!("Missing {name} header"))?
        .to_str()
        .map_err(|_| format!("Invalid {name} header"))?;

    percent_decode(value)
}

fn optional_header(
    request: &tauri::ipc::Request<'_>,
    name: &str,
) -> Result<Option<String>, String> {
    request
        .headers()
        .get(name)
        .map(|value| {
            value
                .to_str()
                .map_err(|_| format!("Invalid {name} header"))
                .and_then(percent_decode)
        })
        .transpose()
}

fn required_u64_header(request: &tauri::ipc::Request<'_>, name: &str) -> Result<u64, String> {
    let value = required_header(request, name)?;
    value
        .parse::<u64>()
        .map_err(|_| format!("Invalid {name} header"))
}

fn percent_decode(value: &str) -> Result<String, String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut chars = value.as_bytes().iter().copied();

    while let Some(byte) = chars.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }

        let high = chars
            .next()
            .ok_or_else(|| "Invalid percent-encoded header".to_string())?;
        let low = chars
            .next()
            .ok_or_else(|| "Invalid percent-encoded header".to_string())?;
        let high = hex_value(high)?;
        let low = hex_value(low)?;
        bytes.push((high << 4) | low);
    }

    String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 header value".to_string())
}

fn hex_value(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("Invalid percent-encoded header".to_string()),
    }
}

/// Plain-language messages for file-IO failures. None of these leak a
/// filesystem path or a raw OS error code to the user.
const SAVE_PDF_ERROR: &str =
    "RaioPDF couldn't save this PDF. Check that the folder is writable and try again.";
const READ_PDF_ERROR: &str =
    "RaioPDF couldn't read this PDF. Check that the file is still there and try again.";
/// A folder-scan claim refused a file because it (or a folder above it)
/// changed to something other than the plain file that was scanned -- most
/// often a symlink swapped in after the scan and before the confirm.
const FOLDER_SCAN_CLAIM_UNSAFE_ERROR: &str =
    "This file changed since it was scanned and was skipped for safety.";
const SAVE_WORD_ERROR: &str =
    "RaioPDF couldn't save this Word document. Check that the folder is writable and try again.";
const OUTPUT_FOLDER_ERROR: &str =
    "RaioPDF couldn't use that output folder. Choose a different folder and try again.";

fn write_pdf_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write_file(path, bytes).map_err(|_| SAVE_PDF_ERROR.to_string())
}

fn write_pdf_bytes_into_directory(
    directory: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    write_pdf_bytes_into_directory_path(directory, file_name, bytes)
}

fn write_pdf_bytes_into_directory_path(
    directory: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let path = collision_free_output_pdf_path(directory, file_name)?;
    atomic_write_new_file(&path, bytes).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    Ok(path)
}

fn copy_pdf_grant_into_directory(
    entry: &FileGrantEntry,
    directory: &Path,
    file_name: &str,
) -> Result<PathBuf, String> {
    let path = collision_free_output_pdf_path(directory, file_name)?;
    atomic_copy_grant_if_unchanged_new(entry, &path)?;
    Ok(path)
}

fn write_pdf_bytes_atomic_if_unchanged(entry: &FileGrantEntry, bytes: &[u8]) -> Result<(), String> {
    atomic_write_grant_if_unchanged(entry, bytes)
}

fn ensure_grant_file_unchanged(entry: &FileGrantEntry) -> Result<(), String> {
    let snapshot = entry
        .snapshot
        .ok_or("This file could not be verified against its open-time snapshot — reopen it.")?;
    let current = snapshot_file(&entry.path)
        .map_err(|_| "This file changed on disk — reopen it.".to_string())?;

    if current != snapshot {
        return Err("This file changed on disk — reopen it.".to_string());
    }

    Ok(())
}

fn atomic_write_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let permissions = replacement_permissions(path, None)?;
    let mut temp = replacement_temp_file(parent, permissions.as_ref())?;
    temp.write_all(bytes)?;
    apply_replacement_permissions(&temp, permissions)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    persist_atomic_file(temp, path)?;

    sync_parent_dir(parent)
}

fn atomic_write_new_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temp = replacement_temp_file(parent, None)?;
    temp.write_all(bytes)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    persist_atomic_file_noclobber(temp, path)?;

    sync_parent_dir(parent)
}

#[cfg(test)]
fn atomic_copy_file(source: &Path, destination: &Path) -> Result<(), std::io::Error> {
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let mut input = fs::File::open(source)?;
    let permissions = replacement_permissions(destination, Some(source))?;
    let mut temp = replacement_temp_file(parent, permissions.as_ref())?;
    io::copy(&mut input, temp.as_file_mut())?;
    apply_replacement_permissions(&temp, permissions)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    persist_atomic_file(temp, destination)?;

    sync_parent_dir(parent)
}

fn atomic_write_grant_if_unchanged(entry: &FileGrantEntry, bytes: &[u8]) -> Result<(), String> {
    let path = fs::canonicalize(&entry.path)
        .map_err(|error| save_pdf_io_error("resolve-source", &error))?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let permissions = replacement_permissions(&path, None)
        .map_err(|error| save_pdf_io_error("read-permissions", &error))?;
    let mut temp = replacement_temp_file(parent, permissions.as_ref())
        .map_err(|error| save_pdf_io_error("create-temp", &error))?;
    temp.write_all(bytes)
        .map_err(|error| save_pdf_io_error("write-temp", &error))?;
    apply_replacement_permissions(&temp, permissions)
        .map_err(|error| save_pdf_io_error("apply-permissions", &error))?;
    temp.flush()
        .map_err(|error| save_pdf_io_error("flush-temp", &error))?;
    temp.as_file()
        .sync_all()
        .map_err(|error| save_pdf_io_error("sync-temp", &error))?;

    let backup = backup_path_for(&path);
    retry_transient_save_io(
        SAVE_STAGE_ORIGINAL_ATTEMPTS,
        SAVE_STAGE_ORIGINAL_RETRY_DELAY,
        || fs::rename(&path, &backup),
    )
    .map_err(|error| save_pdf_io_error("stage-original", &error))?;

    let result = (|| {
        let backup_entry = FileGrantEntry {
            path: backup.clone(),
            snapshot: entry.snapshot,
        };
        ensure_grant_file_unchanged(&backup_entry)?;
        persist_atomic_file_noclobber(temp, &path)
            .map_err(|error| save_pdf_io_error("install-replacement", &error))?;
        sync_parent_dir(parent).map_err(|error| save_pdf_io_error("sync-folder", &error))
    })();

    match result {
        Ok(()) => {
            // The save itself is complete — the new bytes are durably in
            // place. Backup cleanup must not fail the save: AV scanners and
            // indexers routinely hold a just-renamed file briefly on Windows,
            // and reporting SAVE_PDF_ERROR here told the user a successful
            // save had failed (while stranding the backup).
            remove_save_backup_best_effort(backup);
            Ok(())
        }
        Err(error) => {
            restore_staged_original(&backup, &path).map_err(|restore_error| {
                format!(
                    "RaioPDF couldn't save this PDF, and the original file couldn't be restored. Check the folder and try again. [diagnostic: stage=restore-original; kind={:?}]",
                    restore_error.kind()
                )
            })?;
            Err(error)
        }
    }
}

const SAVE_STAGE_ORIGINAL_ATTEMPTS: usize = 5;
const SAVE_STAGE_ORIGINAL_RETRY_DELAY: Duration = Duration::from_millis(100);
const SAVE_BACKUP_CLEANUP_RETRIES: usize = 5;
const SAVE_BACKUP_CLEANUP_RETRY_DELAY: Duration = Duration::from_millis(400);

fn save_pdf_io_error(stage: &str, error: &io::Error) -> String {
    format!(
        "{SAVE_PDF_ERROR} [diagnostic: stage={stage}; kind={:?}]",
        error.kind()
    )
}

fn retry_transient_save_io<T, F>(
    max_attempts: usize,
    retry_delay: Duration,
    mut operation: F,
) -> Result<T, io::Error>
where
    F: FnMut() -> Result<T, io::Error>,
{
    debug_assert!(max_attempts > 0);

    for attempt in 1..=max_attempts {
        match operation() {
            Ok(value) => return Ok(value),
            Err(error)
                if attempt < max_attempts
                    && matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock
                    ) =>
            {
                std::thread::sleep(retry_delay);
            }
            Err(error) => return Err(error),
        }
    }

    unreachable!("a positive attempt count always returns inside the loop")
}

/// Delete the `.…raio-save-backup` staged next to the user's file after a
/// save has already succeeded. A transient lock (AV, indexer) gets a few
/// background retries; if the file is still held, it is simply left behind —
/// each save mints a unique backup name, so a stray one can never corrupt a
/// later save. (The same applies to a backup orphaned by a crash between
/// rename and persist: recovering it on the next open would mean scanning the
/// user's directories, which RaioPDF deliberately does not do.)
fn remove_save_backup_best_effort(backup: PathBuf) {
    match fs::remove_file(&backup) {
        Ok(()) => return,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(_) => {}
    }
    std::thread::spawn(move || {
        for _ in 0..SAVE_BACKUP_CLEANUP_RETRIES {
            std::thread::sleep(SAVE_BACKUP_CLEANUP_RETRY_DELAY);
            match fs::remove_file(&backup) {
                Ok(()) => return,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                Err(_) => {}
            }
        }
    });
}

fn atomic_copy_grant_if_unchanged(
    entry: &FileGrantEntry,
    destination: &Path,
) -> Result<(), String> {
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let mut input = fs::File::open(&entry.path).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    let permissions = replacement_permissions(destination, Some(&entry.path))
        .map_err(|_| SAVE_PDF_ERROR.to_string())?;
    let mut temp = replacement_temp_file(parent, permissions.as_ref())
        .map_err(|_| SAVE_PDF_ERROR.to_string())?;
    io::copy(&mut input, temp.as_file_mut()).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    apply_replacement_permissions(&temp, permissions).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    temp.flush().map_err(|_| SAVE_PDF_ERROR.to_string())?;
    temp.as_file()
        .sync_all()
        .map_err(|_| SAVE_PDF_ERROR.to_string())?;

    ensure_grant_file_unchanged(entry)?;
    persist_atomic_file(temp, destination)
        .and_then(|_| sync_parent_dir(parent))
        .map_err(|_| SAVE_PDF_ERROR.to_string())
}

fn atomic_copy_grant_if_unchanged_new(
    entry: &FileGrantEntry,
    destination: &Path,
) -> Result<(), String> {
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let mut input = fs::File::open(&entry.path).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    let permissions = replacement_permissions(destination, Some(&entry.path))
        .map_err(|_| SAVE_PDF_ERROR.to_string())?;
    let mut temp = replacement_temp_file(parent, permissions.as_ref())
        .map_err(|_| SAVE_PDF_ERROR.to_string())?;
    io::copy(&mut input, temp.as_file_mut()).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    apply_replacement_permissions(&temp, permissions).map_err(|_| SAVE_PDF_ERROR.to_string())?;
    temp.flush().map_err(|_| SAVE_PDF_ERROR.to_string())?;
    temp.as_file()
        .sync_all()
        .map_err(|_| SAVE_PDF_ERROR.to_string())?;

    ensure_grant_file_unchanged(entry)?;
    persist_atomic_file_noclobber(temp, destination)
        .and_then(|_| sync_parent_dir(parent))
        .map_err(|_| SAVE_PDF_ERROR.to_string())
}

fn atomic_copy_docx_grant_if_unchanged(
    entry: &FileGrantEntry,
    destination: &Path,
) -> Result<(), String> {
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let mut input = fs::File::open(&entry.path).map_err(|_| SAVE_WORD_ERROR.to_string())?;
    let permissions = replacement_permissions(destination, Some(&entry.path))
        .map_err(|_| SAVE_WORD_ERROR.to_string())?;
    let mut temp = replacement_temp_file(parent, permissions.as_ref())
        .map_err(|_| SAVE_WORD_ERROR.to_string())?;
    io::copy(&mut input, temp.as_file_mut()).map_err(|_| SAVE_WORD_ERROR.to_string())?;
    apply_replacement_permissions(&temp, permissions).map_err(|_| SAVE_WORD_ERROR.to_string())?;
    temp.flush().map_err(|_| SAVE_WORD_ERROR.to_string())?;
    temp.as_file()
        .sync_all()
        .map_err(|_| SAVE_WORD_ERROR.to_string())?;

    ensure_grant_file_unchanged(entry)?;
    persist_atomic_file(temp, destination)
        .and_then(|_| sync_parent_dir(parent))
        .map_err(|_| SAVE_WORD_ERROR.to_string())
}

fn persist_atomic_file(temp: tempfile::NamedTempFile, path: &Path) -> Result<(), std::io::Error> {
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn persist_atomic_file_noclobber(
    temp: tempfile::NamedTempFile,
    path: &Path,
) -> Result<(), std::io::Error> {
    temp.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

fn backup_path_for(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| "document.pdf".into());

    parent.join(format!(
        ".{file_name}.{}.{}.raio-save-backup",
        process::id(),
        Uuid::new_v4()
    ))
}

fn restore_staged_original(backup: &Path, destination: &Path) -> Result<(), std::io::Error> {
    match fs::metadata(destination) {
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "destination path was recreated while saving",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::rename(backup, destination)
        }
        Err(error) => Err(error),
    }
}

fn replacement_permissions(
    destination: &Path,
    source_fallback: Option<&Path>,
) -> Result<Option<fs::Permissions>, std::io::Error> {
    match fs::metadata(destination) {
        Ok(metadata) => Ok(Some(metadata.permissions())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => source_fallback
            .map(fs::metadata)
            .transpose()
            .map(|metadata| metadata.map(|metadata| metadata.permissions())),
        Err(error) => Err(error),
    }
}

fn replacement_temp_file(
    parent: &Path,
    permissions: Option<&fs::Permissions>,
) -> Result<tempfile::NamedTempFile, std::io::Error> {
    let mut builder = tempfile::Builder::new();
    apply_default_create_permissions(&mut builder, permissions);
    builder.tempfile_in(parent)
}

fn apply_replacement_permissions(
    temp: &tempfile::NamedTempFile,
    permissions: Option<fs::Permissions>,
) -> Result<(), std::io::Error> {
    if let Some(permissions) = permissions {
        temp.as_file().set_permissions(permissions)?;
    }

    Ok(())
}

#[cfg(unix)]
fn apply_default_create_permissions(
    builder: &mut tempfile::Builder,
    permissions: Option<&fs::Permissions>,
) {
    use std::os::unix::fs::PermissionsExt;

    if permissions.is_none() {
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
}

#[cfg(not(unix))]
fn apply_default_create_permissions(
    _builder: &mut tempfile::Builder,
    _permissions: Option<&fs::Permissions>,
) {
}

fn sync_parent_dir(parent: &Path) -> Result<(), std::io::Error> {
    if let Ok(parent_dir) = fs::File::open(parent) {
        let _ = parent_dir.sync_all();
    }

    Ok(())
}

fn saved_pdf(path: &Path, file_grants: &FileGrants) -> Result<SavedPdf, String> {
    Ok(SavedPdf {
        name: file_name(path),
        file_grant: file_grants.grant(path.to_path_buf())?,
    })
}

fn saved_docx(path: &Path, file_grants: &FileGrants) -> Result<SavedDocx, String> {
    Ok(SavedDocx {
        name: file_name(path),
        file_grant: file_grants.grant(path.to_path_buf())?,
    })
}

fn ensure_docx_source(path: &Path) -> Result<(), String> {
    let extension_ok = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("docx"))
        .unwrap_or(false);
    if extension_ok {
        Ok(())
    } else {
        Err("Source file is not a Word document.".to_string())
    }
}

fn validate_output_directory(path: &Path) -> Result<PathBuf, String> {
    let path = fs::canonicalize(path).map_err(|_| OUTPUT_FOLDER_ERROR.to_string())?;
    let metadata = fs::metadata(&path).map_err(|_| OUTPUT_FOLDER_ERROR.to_string())?;

    if !metadata.is_dir() {
        return Err("Selected output location is not a folder".to_string());
    }

    Ok(path)
}

fn collision_free_output_pdf_path(directory: &Path, file_name: &str) -> Result<PathBuf, String> {
    let file_name = sanitize_pdf_file_name(file_name);
    let path = directory.join(&file_name);

    if !path.exists() {
        return Ok(path);
    }

    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled");

    for suffix in 2..10_000 {
        let candidate = directory.join(format!("{stem} ({suffix}).pdf"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }

    Err(format!(
        "Could not choose an available filename for {}",
        file_name
    ))
}

fn sanitize_pdf_file_name(file_name: &str) -> String {
    let mut sanitized = file_name
        .trim()
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect::<String>();

    sanitized = sanitized.trim_matches([' ', '.']).to_string();

    if sanitized.is_empty() {
        sanitized = "Untitled".to_string();
    }

    ensure_pdf_extension(&sanitized)
}

struct ConvertedDocxForAdd {
    grant: String,
    name: String,
    size_bytes: u64,
    page_count: u32,
}

#[cfg(target_os = "macos")]
fn convert_one_docx_for_add_with_macos_session(
    app: &tauri::AppHandle,
    file_grants: &FileGrants,
    toolchain: &engine_sidecar_core::path_ops::PathOpsToolchain,
    session: &mut core_word::MacosWordConversionSession,
    input: &Path,
    source_name: &str,
    markup: core_word::MarkupMode,
) -> Result<ConvertedDocxForAdd, engine_sidecar_core::path_ops::PathOpError> {
    let work_dir = path_ops::OpWorkDir::create(app)?;
    let output_name = converted_pdf_name_for_word_input(input, source_name);
    let output_path = work_dir.path().join(&output_name);

    session.convert_docx_to_pdf_with_toolchain(toolchain, input, &output_path, markup)?;
    let page_count = engine_sidecar_core::path_ops::page_count(toolchain, &output_path)?;
    let size_bytes = fs::metadata(&output_path)
        .map(|metadata| metadata.len())
        .map_err(|error| engine_sidecar_core::path_ops::PathOpError {
            code: "IO_ERROR",
            message: format!("cannot stat converted PDF: {error}"),
        })?;

    let grant = file_grants.grant(output_path).map_err(|message| {
        engine_sidecar_core::path_ops::PathOpError {
            code: "IO_ERROR",
            message,
        }
    })?;
    work_dir.keep();

    Ok(ConvertedDocxForAdd {
        grant,
        name: output_name,
        size_bytes,
        page_count,
    })
}

#[cfg(not(target_os = "macos"))]
async fn convert_one_docx_for_add(
    app: &tauri::AppHandle,
    file_grants: &FileGrants,
    input: &Path,
    source_name: &str,
    markup: core_word::MarkupMode,
) -> Result<ConvertedDocxForAdd, engine_sidecar_core::path_ops::PathOpError> {
    let toolchain = path_ops::discover_toolchain(app);
    let work_dir = path_ops::OpWorkDir::create(app)?;
    let output_name = converted_pdf_name_for_word_input(input, source_name);
    let output_path = work_dir.path().join(&output_name);

    let (page_count, size_bytes) = {
        let input = input.to_path_buf();
        let output_path = output_path.clone();
        let toolchain_for_work = toolchain.clone();
        path_ops::on_blocking_pool(move || {
            core_word::convert_docx_to_pdf_with_toolchain(
                &toolchain_for_work,
                &input,
                &output_path,
                markup,
            )?;
            let page_count =
                engine_sidecar_core::path_ops::page_count(&toolchain_for_work, &output_path)?;
            let size_bytes = fs::metadata(&output_path)
                .map(|metadata| metadata.len())
                .map_err(|error| engine_sidecar_core::path_ops::PathOpError {
                    code: "IO_ERROR",
                    message: format!("cannot stat converted PDF: {error}"),
                })?;
            Ok((page_count, size_bytes))
        })
        .await?
    };

    let grant = file_grants.grant(output_path).map_err(|message| {
        engine_sidecar_core::path_ops::PathOpError {
            code: "IO_ERROR",
            message,
        }
    })?;
    work_dir.keep();

    Ok(ConvertedDocxForAdd {
        grant,
        name: output_name,
        size_bytes,
        page_count,
    })
}

fn emit_docx_done_error(app: &tauri::AppHandle, index: usize, total: usize, error: &DocxAddError) {
    let _ = app.emit(
        DOCX_CONVERT_FILE_DONE_EVENT,
        DocxConvertDonePayload {
            index,
            total,
            file: error.name.clone(),
            status: "error".to_string(),
            grant: None,
            name: None,
            page_count: None,
            error: Some(error.message.clone()),
        },
    );
}

fn converted_pdf_name_for_word_input(input: &Path, fallback_name: &str) -> String {
    let stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .or_else(|| {
            Path::new(fallback_name)
                .file_stem()
                .and_then(|stem| stem.to_str())
        })
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or("converted");
    let sanitized = stem
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect::<String>();
    format!("{sanitized}.pdf")
}

fn require_pdf_extension(path: &Path) -> Result<(), String> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        return Ok(());
    }

    Err("Selected file is not a PDF".to_string())
}

fn require_pdf_or_docx_extension(path: &Path) -> Result<(), String> {
    if is_pdf_path(path) || is_docx_path(path) {
        return Ok(());
    }

    Err("Selected file is not a PDF or Word document".to_string())
}

fn require_docx_extension(path: &Path) -> Result<(), String> {
    if is_docx_path(path) {
        return Ok(());
    }

    Err("Selected file is not a Word document".to_string())
}

fn picked_add_source(path: &Path) -> PickedAddSource {
    if is_docx_path(path) {
        PickedAddSource::Docx
    } else {
        PickedAddSource::Pdf
    }
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

fn is_docx_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("docx"))
}

fn validate_pdf_file_arg(path: &Path) -> Result<PathBuf, String> {
    require_pdf_extension(path)?;

    let metadata = fs::metadata(path).map_err(|error| {
        format!(
            "Could not inspect PDF at {}: {error}",
            path.to_string_lossy()
        )
    })?;
    if !metadata.is_file() {
        return Err("PDF argument is not a file".to_string());
    }

    fs::File::open(path)
        .map_err(|error| format!("Could not read PDF at {}: {error}", path.to_string_lossy()))?;
    Ok(path.to_path_buf())
}

fn startup_pdf_args_from_args<I>(args: I) -> (Vec<PathBuf>, Vec<String>)
where
    I: IntoIterator<Item = PathBuf>,
{
    let mut paths = Vec::new();
    let mut diagnostics = Vec::new();

    for arg in args {
        match validate_pdf_file_arg(&arg) {
            Ok(path) => paths.push(path),
            Err(error) => diagnostics.push(format!(
                "Ignoring startup file argument {}: {error}",
                arg.to_string_lossy()
            )),
        }
    }

    (paths, diagnostics)
}

#[cfg(target_os = "macos")]
fn queue_opened_pdf_path(app: &tauri::AppHandle, path: PathBuf) -> Result<(), String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("app data dir unavailable: {error}"))?;
    path_ops::adopt_containing_output_dir(&app_data_dir, &path);
    // `try_state`, never `state`: this can run from tao's non-unwinding
    // `application_open_urls` callback, where `state`'s panic would abort.
    let pending_pdf_bytes = app
        .try_state::<PendingPdfBytes>()
        .ok_or_else(|| STATE_NOT_READY.to_string())?;
    let file_grants = app
        .try_state::<FileGrants>()
        .ok_or_else(|| STATE_NOT_READY.to_string())?;
    let startup_pdf = app
        .try_state::<StartupPdf>()
        .ok_or_else(|| STATE_NOT_READY.to_string())?;
    let pdf = opened_pdf_for_path(path, pending_pdf_bytes.inner(), file_grants.inner())?;
    startup_pdf.push(pdf)?;
    let _ = app.emit(OPENED_PDF_EVENT, ());
    Ok(())
}

/// Record a Finder-open failure without panicking — same non-unwinding callback
/// constraint as [`queue_opened_pdf_path`].
#[cfg(target_os = "macos")]
fn record_finder_open_error(app: &tauri::AppHandle, error: &str) {
    if let Some(diagnostics) = app.try_state::<AppDiagnostics>() {
        let _ = diagnostics.record_shell_event("finder-open", error);
    }
}

fn open_in_new_window_path(path: &Path) -> Result<(), String> {
    open_in_new_window_path_with(path, spawn_detached_new_window)
}

fn open_in_new_window_path_with<F>(path: &Path, spawn: F) -> Result<(), String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    let path = validate_pdf_file_arg(path)?;
    spawn(&path)
}

fn spawn_detached_new_window(path: &Path) -> Result<(), String> {
    let exe = env::current_exe().map_err(|error| format!("Could not find current app: {error}"))?;
    Command::new(exe)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not open PDF in a new window: {error}"))
}

fn ensure_pdf_extension(file_name: &str) -> String {
    if file_name.to_ascii_lowercase().ends_with(".pdf") {
        file_name.to_string()
    } else {
        format!("{file_name}.pdf")
    }
}

fn ensure_docx_extension(file_name: &str) -> String {
    if file_name.to_ascii_lowercase().ends_with(".docx") {
        file_name.to_string()
    } else {
        format!("{file_name}.docx")
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Untitled.pdf")
        .to_string()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .manage(NativeMenuStateStore::default())
        .manage(UnsavedWorkState::default())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            macos_termination::install(app.handle()).map_err(io::Error::other)?;

            // The WebDriver dialog canary drives the app through
            // @wdio/tauri-service, which requires the companion `tauri-plugin-wdio`
            // (execute/mock/log-forwarding + window-state commands). Register it and
            // grant its capability ONLY under the e2e-webdriver feature: the plugin
            // is never compiled into a release build, and the capability lives
            // outside the auto-discovered `capabilities/` dir (embedded here via
            // include_str!) so release builds never reference `wdio:*` permissions.
            #[cfg(feature = "e2e-webdriver")]
            {
                app.handle().plugin(tauri_plugin_wdio::init())?;
                app.add_capability(include_str!("../capabilities-e2e/wdio.json"))?;
            }
            app.set_menu(build_native_menu(app.handle())?)?;
            let app_data_dir = app.path().app_data_dir()?;
            let resource_dir = app.path().resource_dir().ok();
            // Identity first: everything stamped with this instance's id
            // (session marker, path-op owner markers) must be written only
            // while the identity's lock file is already held, so other
            // instances' liveness probes can never race a startup.
            let instance_identity = instance::init_current(&app_data_dir);
            let diagnostics = AppDiagnostics::new(
                app_data_dir.clone(),
                instance_identity.map(|identity| identity.id().to_string()),
            );
            let _ = diagnostics.capture_pending_crash_for_startup();
            let _ = diagnostics.mark_session_running();
            diagnostics.install_panic_hook();
            let _ = diagnostics.record_shell_event("startup", "RaioPDF shell started");
            let manager = sidecar::SidecarManager::new(sidecar::SidecarConfig::from_env(
                app_data_dir.clone(),
                resource_dir,
            ));
            if let Err(error) = mcp::refresh_appimage_launcher(app.handle()) {
                let _ = diagnostics.record_shell_event("mcp-launcher", &error);
            }
            app.manage(manager);
            app.manage(diagnostics);
            app.manage(PendingPdfBytes::default());
            app.manage(FileGrants::default());
            app.manage(DirectoryGrants::default());
            app.manage(FolderScans::default());
            app.manage(DroppedUploads::default());
            app.manage(path_ops::ProtectedOutputTargets::default());
            app.manage(StartupPdf::default());
            app.manage(path_ops::PathOpJobs::default());
            app.manage(print::PrintJobs::default());
            app.manage(word::WordCapabilityCache::default());

            // Finder can hand us the launch document before this hook runs, in
            // which case the open-urls handler parked the path rather than
            // touching state that did not exist yet. It exists now — drain it.
            #[cfg(target_os = "macos")]
            {
                let parked = EARLY_OPENED_PATHS
                    .lock()
                    .map(|mut paths| std::mem::take(&mut *paths))
                    .unwrap_or_default();
                for path in parked {
                    if let Err(error) = queue_opened_pdf_path(app.handle(), path) {
                        record_finder_open_error(app.handle(), &error);
                    }
                }
            }

            let (startup_pdf_paths, startup_arg_diagnostics) =
                startup_pdf_args_from_args(env::args_os().skip(1).map(PathBuf::from));
            for message in startup_arg_diagnostics {
                let _ = app
                    .state::<AppDiagnostics>()
                    .record_shell_event("startup-arg", &message);
            }
            for path in startup_pdf_paths {
                // An "Open in New Window" handoff points at the spawning
                // instance's path-op output dir — adopt it so it survives
                // sweeps after that instance exits (including our own below).
                path_ops::adopt_containing_output_dir(&app_data_dir, &path);
                match opened_pdf_for_path(
                    path,
                    app.state::<PendingPdfBytes>().inner(),
                    app.state::<FileGrants>().inner(),
                ) {
                    Ok(pdf) => {
                        let _ = app.state::<StartupPdf>().push(pdf);
                    }
                    Err(error) => {
                        let _ = app.state::<AppDiagnostics>().record_shell_event(
                            "startup-arg",
                            &format!("Ignoring startup PDF: {error}"),
                        );
                    }
                }
            }

            // Grants are in-memory, so a path-op temp dir is dead once the
            // instance that created it has exited — but other instances may
            // be running right now ("Open in New Window", the .pdf file
            // association), so the sweep only reclaims dirs whose owner is
            // gone. Runs off the startup path.
            std::thread::spawn(move || path_ops::purge_stale_outputs(&app_data_dir));
            Ok(())
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();

            if id == MENU_EXIT || id == MENU_QUIT {
                request_app_exit(app);
                return;
            }

            let focused = app
                .webview_windows()
                .into_values()
                .find(|window| window.is_focused().unwrap_or(false));
            let fallback_to_main = focused.is_none();
            if let Some(webview) = focused.or_else(|| app.get_webview_window("main")) {
                if fallback_to_main {
                    let _ = webview.show();
                    let _ = webview.unminimize();
                    let _ = webview.set_focus();
                }
                let _ = webview.emit(MENU_EVENT, id);
            }
        })
        .on_window_event(|window, event| match event {
            #[cfg(not(target_os = "macos"))]
            tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                // The close decision belongs to the native shell. A renderer
                // under memory pressure may be unable to run a JS
                // `onCloseRequested` callback, which previously made the X,
                // Alt+F4, and taskbar Close appear to do nothing. The UI keeps
                // the shell's unsaved flag current, so this path needs no
                // webview round trip at close time.
                api.prevent_close();
                request_app_exit(window.app_handle());
            }
            tauri::WindowEvent::Focused(true) => {
                let Some(store) = window.try_state::<NativeMenuStateStore>() else {
                    return;
                };
                let state = store
                    .0
                    .lock()
                    .ok()
                    .and_then(|states| states.get(window.label()).copied());
                if let Some(state) = state {
                    let _ = apply_native_menu_state(window.app_handle(), state);
                }
            }
            tauri::WindowEvent::Destroyed => {
                if let Some(store) = window.try_state::<NativeMenuStateStore>() {
                    if let Ok(mut states) = store.0.lock() {
                        states.remove(window.label());
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            sync_native_menu_state,
            set_unsaved_state,
            open_pdf_dialog,
            take_startup_pdf,
            open_pdf_in_new_window_dialog,
            open_in_new_window,
            read_opened_pdf_bytes,
            dropped_pdf_begin,
            dropped_pdf_append,
            dropped_pdf_finish,
            dropped_pdf_abort,
            read_pdf_range,
            pick_pdfs_for_add,
            scan_folder_for_add,
            claim_folder_scan,
            pick_pdf_for_word,
            pick_docx_for_import,
            convert_docx_for_add,
            save_pdf_dialog,
            save_docx_dialog,
            save_pdf_to_path,
            save_pdf_copy_dialog,
            pick_output_directory,
            save_pdf_into_dir,
            save_pdf_copy_into_dir,
            sidecar::engine_start,
            sidecar::engine_status,
            sidecar::engine_stop,
            diagnostics::diagnostics_record_event,
            diagnostics::diagnostics_scrub_text,
            diagnostics::diagnostics_export_dialog,
            diagnostics::crash_report_take_pending,
            diagnostics::crash_report_save_dialog,
            diagnostics::crash_report_never_ask,
            diagnostics::crash_report_is_opted_out,
            diagnostics::crash_report_set_opted_out,
            mcp::mcp_status,
            mcp::mcp_set_enabled,
            mcp::build_production_set,
            mcp::read_production_continuation,
            mcp::batch_cleanup,
            mcp::build_filing_packet,
            mcp::hash_file_for_grant,
            path_ops::path_ops_status,
            path_ops::path_op_cancel,
            path_ops::path_op_page_count,
            path_ops::path_op_document_facts,
            path_ops::path_op_inspect_protection,
            path_ops::reveal_file_grant,
            path_ops::open_package_root,
            path_ops::pick_protected_output_target,
            path_ops::release_protected_output_target,
            path_ops::protect_to_target,
            path_ops::path_op_decrypt,
            path_ops::path_op_extract_pages,
            path_ops::path_op_merge,
            path_ops::path_op_insert_pages,
            path_ops::path_op_replace_page,
            path_ops::path_op_build_binder,
            path_ops::path_op_apply_edits,
            path_ops::path_op_split_by_max_bytes,
            path_ops::path_op_prepare_filing,
            path_ops::path_op_ocr,
            path_ops::path_op_repair,
            path_ops::path_op_redact_areas,
            path_ops::path_op_linearize,
            path_ops::path_op_compress,
            path_ops::path_op_sanitize,
            path_ops::path_op_normalize,
            path_ops::path_op_scrub_metadata,
            path_ops::path_op_bates_stamp,
            path_ops::path_op_page_numbers,
            path_ops::path_op_watermark,
            path_ops::path_op_release_output,
            open_source_licenses,
            print::print_status,
            print::print_list_printers,
            print::print_printer_capabilities,
            print::print_pdf,
            print::print_cancel,
            word::word_capability,
            word::word_convert_docx,
            word::word_pdf_has_text_layer,
            word::word_reflow_pdf_to_docx
        ])
        .build(tauri::generate_context!())
        .expect("failed to build RaioPDF shell")
        .run(|app_handle, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                for url in urls {
                    let Ok(path) = url.to_file_path() else {
                        record_finder_open_error(app_handle, "Finder supplied a non-file URL");
                        continue;
                    };
                    // Launch-by-open delivers this before `setup` manages the
                    // state there is to queue into; park it for setup to drain.
                    if app_handle.try_state::<StartupPdf>().is_none() {
                        if let Ok(mut parked) = EARLY_OPENED_PATHS.lock() {
                            parked.push(path);
                        }
                        continue;
                    }
                    if let Err(error) = queue_opened_pdf_path(app_handle, path) {
                        record_finder_open_error(app_handle, &error);
                    }
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { api, .. },
                ..
            } if label == "main" => {
                api.prevent_close();
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Destroyed,
                ..
            } => {
                if label == "main" {
                    let _ = app_handle
                        .state::<AppDiagnostics>()
                        .record_shell_event("shutdown", "main window destroyed");
                    let _ = app_handle.state::<AppDiagnostics>().mark_session_clean();
                    app_handle.state::<sidecar::SidecarManager>().shutdown();
                }
            }
            // The deepest shared exit hook: Tauri dispatches RunEvent::Exit on
            // every exit path — window close AND `app.exit(0)` (menu exit, the
            // process plugin), which skips window destruction entirely and
            // used to orphan the engine java process. The Destroyed hook above
            // stays as belt and braces; `shutdown()` is idempotent.
            tauri::RunEvent::Exit => {
                let _ = app_handle
                    .state::<AppDiagnostics>()
                    .record_shell_event("shutdown", "app exiting");
                let _ = app_handle.state::<AppDiagnostics>().mark_session_clean();
                app_handle.state::<sidecar::SidecarManager>().shutdown();
            }
            _ => {}
        });
}

#[tauri::command]
fn sync_native_menu_state(
    window: tauri::WebviewWindow,
    state: NativeMenuState,
    store: tauri::State<'_, NativeMenuStateStore>,
) -> Result<(), String> {
    store
        .0
        .lock()
        .map_err(|_| "native menu state lock poisoned".to_string())?
        .insert(window.label().to_string(), state);

    if window.is_focused().unwrap_or(false) {
        apply_native_menu_state(window.app_handle(), state).map_err(|error| error.to_string())?;
    }

    Ok(())
}

/// The UI reports its dirty aggregate (any dirty tab, pending annotation
/// edits, unapplied redaction marks) whenever it changes, so the quit path
/// can consult it without a webview round trip at quit time.
#[tauri::command]
fn set_unsaved_state(state: tauri::State<'_, UnsavedWorkState>, unsaved: bool) {
    state.unsaved.store(unsaved, Ordering::SeqCst);
}

/// The guarded native close/quit path. It owns Windows/Linux window-close
/// requests and every native-menu Exit; on macOS it owns the app-menu Quit.
/// With unsaved work reported by the webview, confirm before exiting. The
/// dialog is non-blocking so the main thread keeps pumping events while it is
/// up. macOS Dock Quit and OS logout are intercepted by the AppKit
/// `applicationShouldTerminate:` hook in `macos_termination`.
fn request_app_exit(app: &tauri::AppHandle) {
    let unsaved_state = app.state::<UnsavedWorkState>();
    if !unsaved_state.unsaved.load(Ordering::SeqCst) {
        perform_app_exit(app);
        return;
    }
    if unsaved_state
        .quit_prompt_active
        .swap(true, Ordering::SeqCst)
    {
        return;
    }

    show_unsaved_exit_confirmation(app, |app, confirmed| {
        complete_unsaved_exit_decision(app, confirmed);
    });
}

/// Starts the same unsaved-work confirmation for AppKit's Dock Quit and OS
/// logout request. `true` tells the delegate to return `NSTerminateLater` and
/// wait for the dialog callback to reply to AppKit.
#[cfg(target_os = "macos")]
fn request_macos_termination(app: &tauri::AppHandle) -> bool {
    let unsaved_state = app.state::<UnsavedWorkState>();
    if !unsaved_state.unsaved.load(Ordering::SeqCst) {
        return false;
    }
    let prompt_was_active = unsaved_state
        .quit_prompt_active
        .swap(true, Ordering::SeqCst);
    // If the menu prompt came first, its callback becomes responsible for
    // replying to this deferred AppKit request. A second Dock/logout request
    // remains coalesced with the same pending reply and cannot stack dialogs.
    let termination_was_pending = unsaved_state
        .macos_termination_pending
        .swap(true, Ordering::SeqCst);
    if prompt_was_active || termination_was_pending {
        return true;
    }

    show_unsaved_exit_confirmation(app, |app, confirmed| {
        complete_unsaved_exit_decision(app, confirmed);
    });
    true
}

fn complete_unsaved_exit_decision(app: &tauri::AppHandle, confirmed: bool) {
    #[cfg(target_os = "macos")]
    if app
        .state::<UnsavedWorkState>()
        .macos_termination_pending
        .swap(false, Ordering::SeqCst)
    {
        macos_termination::reply_to_termination(app, confirmed);
        return;
    }

    if confirmed {
        perform_app_exit(app);
    }
}

fn show_unsaved_exit_confirmation<F>(app: &tauri::AppHandle, on_decision: F)
where
    F: FnOnce(&tauri::AppHandle, bool) + Send + 'static,
{
    // The window may be hidden (macOS close-to-Dock keeps the app running);
    // surface it so the confirm has visible context.
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }

    let app_handle = app.clone();
    app.dialog()
        .message("Quit RaioPDF and discard unsaved changes?")
        .title("Unsaved changes")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Discard and Quit".to_string(),
            "Cancel".to_string(),
        ))
        .show(move |confirmed| {
            app_handle
                .state::<UnsavedWorkState>()
                .quit_prompt_active
                .store(false, Ordering::SeqCst);
            on_decision(&app_handle, confirmed);
        });
}

fn perform_app_exit(app: &tauri::AppHandle) {
    let _ = app
        .state::<AppDiagnostics>()
        .record_shell_event("shutdown", "menu exit requested");
    let _ = app.state::<AppDiagnostics>().mark_session_clean();
    // `app.exit(0)` skips window destruction, so the Destroyed hook never
    // fires on this path. RunEvent::Exit also stops the sidecar; doing it
    // here too is belt and braces against the engine java process outliving
    // the app.
    app.state::<sidecar::SidecarManager>().shutdown();
    app.exit(0);
}

fn apply_native_menu_state<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: NativeMenuState,
) -> tauri::Result<()> {
    let Some(menu) = app.menu() else {
        return Ok(());
    };

    let enabled = native_menu_enabled_state(state);
    for (id, value) in enabled {
        for top_level in menu.items()? {
            let Some(submenu) = top_level.as_submenu() else {
                continue;
            };
            let Some(item) = submenu.get(id) else {
                continue;
            };
            if let Some(item) = item.as_menuitem() {
                item.set_enabled(value)?;
            }
        }
    }

    Ok(())
}

fn native_menu_enabled_state(state: NativeMenuState) -> [(&'static str, bool); 12] {
    [
        ("file:save", state.has_document),
        ("file:save-as", state.has_document),
        ("file:export-pdfa", state.has_document),
        (
            "file:export-docx",
            state.has_document && state.word_available,
        ),
        ("file:import-docx", state.word_available),
        ("file:print", state.has_document),
        ("file:protect", state.has_document),
        ("file:properties", state.has_document),
        ("edit:undo", state.has_document && state.can_undo),
        ("view:zoom-in", state.has_document),
        ("view:zoom-out", state.has_document),
        ("view:fit", state.has_document),
    ]
}

fn native_menu_item<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    id: &str,
    text: &str,
    enabled: bool,
    accelerator: Option<&str>,
) -> tauri::Result<tauri::menu::MenuItem<R>> {
    let mut builder = MenuItemBuilder::with_id(id, text).enabled(enabled);
    if let Some(accelerator) = accelerator {
        builder = builder.accelerator(accelerator);
    }
    builder.build(app)
}

fn build_native_menu<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<Menu<R>> {
    let policy = native_menu_policy(if cfg!(target_os = "macos") {
        NativeMenuPlatform::MacOs
    } else {
        NativeMenuPlatform::Windows
    });

    let open = native_menu_item(app, "file:open", "Open...", true, Some("CmdOrCtrl+O"))?;
    let open_new = native_menu_item(
        app,
        "file:open-new-window",
        "Open in New Window...",
        true,
        Some("CmdOrCtrl+Shift+O"),
    )?;
    let import_docx = native_menu_item(
        app,
        "file:import-docx",
        "Import Word Document (.docx, experimental)...",
        false,
        None,
    )?;
    let save = native_menu_item(app, "file:save", "Save", false, Some("CmdOrCtrl+S"))?;
    let save_as = native_menu_item(
        app,
        "file:save-as",
        "Save As...",
        false,
        Some("CmdOrCtrl+Shift+S"),
    )?;
    let export_pdfa = native_menu_item(
        app,
        "file:export-pdfa",
        "Export PDF/A (archival format)...",
        false,
        None,
    )?;
    let export_docx = native_menu_item(
        app,
        "file:export-docx",
        "Export Editable Word (.docx, experimental)...",
        false,
        None,
    )?;
    let print = native_menu_item(app, "file:print", "Print...", false, Some("CmdOrCtrl+P"))?;
    let protect = native_menu_item(app, "file:protect", "Create Protected Copy...", false, None)?;
    let properties = native_menu_item(app, "file:properties", "Document Properties", false, None)?;
    let diagnostics = native_menu_item(
        app,
        "file:export-diagnostics",
        "Export Diagnostics...",
        true,
        None,
    )?;
    let settings = native_menu_item(
        app,
        "file:preferences",
        "Settings...",
        true,
        Some("CmdOrCtrl+,"),
    )?;
    let open_raio = native_menu_item(
        app,
        "file:open-raio-to-ai",
        "Open Raio to AI...",
        true,
        None,
    )?;
    let about = native_menu_item(app, "file:about-macrify", "About RaioPDF", true, None)?;
    let exit = native_menu_item(app, MENU_EXIT, "Exit", true, None)?;
    // Custom Quit instead of `.quit_with_text(..)`: the predefined item's
    // `terminate:` bypasses the run loop, so the unsaved-work quit guard in
    // `request_app_exit` would never see Cmd+Q. Same label, same key
    // equivalent, but routed through `on_menu_event`.
    let quit = native_menu_item(app, MENU_QUIT, "Quit RaioPDF", true, Some("CmdOrCtrl+Q"))?;

    let file = SubmenuBuilder::new(app, "File")
        .item(&open)
        .item(&open_new)
        .item(&import_docx)
        .item(&save)
        .item(&save_as)
        .separator()
        .item(&export_pdfa)
        .item(&export_docx)
        .item(&print)
        .item(&protect)
        .item(&properties)
        .separator()
        .item(&diagnostics);
    let file = if policy.file_has_app_commands {
        file.separator()
            .item(&settings)
            .item(&open_raio)
            .separator()
            .item(&about)
            .separator()
            .item(&exit)
    } else {
        file
    }
    .build()?;
    // Keep the accelerator in the webview so text controls retain their native undo stack.
    let undo = native_menu_item(app, "edit:undo", "Undo", false, None)?;
    let edit = SubmenuBuilder::new(app, "Edit").item(&undo);
    let edit = if policy.native_edit_items {
        edit.separator().cut().copy().paste().select_all()
    } else {
        edit
    }
    .build()?;
    let zoom_in = native_menu_item(
        app,
        "view:zoom-in",
        "Zoom In",
        false,
        Some("CmdOrCtrl+Plus"),
    )?;
    let zoom_out = native_menu_item(
        app,
        "view:zoom-out",
        "Zoom Out",
        false,
        Some("CmdOrCtrl+Minus"),
    )?;
    let fit = native_menu_item(
        app,
        "view:fit",
        "Fit Page",
        false,
        Some(policy.fit_accelerator),
    )?;
    let view = SubmenuBuilder::new(app, "View")
        .item(&zoom_in)
        .item(&zoom_out)
        .item(&fit)
        .build()?;
    let help_item = native_menu_item(app, "help:open", "RaioPDF Help", true, None)?;
    let help = SubmenuBuilder::new(app, "Help").item(&help_item).build()?;

    let application = policy.app_menu.then(|| {
        SubmenuBuilder::new(app, "RaioPDF")
            .item(&about)
            .separator()
            .item(&settings)
            .item(&open_raio)
            .separator()
            .services()
            .separator()
            .hide()
            .hide_others()
            .show_all()
            .separator()
            .item(&quit)
            .build()
    });
    let application = application.transpose()?;
    let window = policy.window_menu.then(|| {
        SubmenuBuilder::new(app, "Window")
            .minimize()
            .fullscreen()
            .separator()
            .close_window()
            .build()
    });
    let window = window.transpose()?;

    let menu = MenuBuilder::new(app);
    let menu = if let Some(application) = application.as_ref() {
        menu.item(application)
    } else {
        menu
    };
    let menu = menu.item(&file).item(&edit).item(&view);
    let menu = if let Some(window) = window.as_ref() {
        menu.item(window)
    } else {
        menu
    };
    menu.item(&help).build()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeMenuPlatform {
    Windows,
    MacOs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NativeMenuPolicy {
    app_menu: bool,
    file_has_app_commands: bool,
    native_edit_items: bool,
    window_menu: bool,
    fit_accelerator: &'static str,
}

const fn native_menu_policy(platform: NativeMenuPlatform) -> NativeMenuPolicy {
    match platform {
        NativeMenuPlatform::Windows => NativeMenuPolicy {
            app_menu: false,
            file_has_app_commands: true,
            native_edit_items: false,
            window_menu: false,
            fit_accelerator: "CmdOrCtrl+1",
        },
        NativeMenuPlatform::MacOs => NativeMenuPolicy {
            app_menu: true,
            file_has_app_commands: false,
            native_edit_items: true,
            window_menu: true,
            fit_accelerator: "CmdOrCtrl+0",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Builds a folder tree for the scan tests:
    /// `b.pdf`, `A.pdf`, `notes.txt`, `.hidden.pdf`, `nested/inner.pdf`,
    /// `nested/deeper/deep.pdf`, `.hidden-folder/secret.pdf`.
    fn scan_fixture_tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::write(root.join("b.pdf"), b"%PDF-1.7 b").expect("b.pdf");
        fs::write(root.join("A.pdf"), b"%PDF-1.7 a").expect("A.pdf");
        fs::write(root.join("notes.txt"), b"not a pdf").expect("notes.txt");
        fs::write(root.join(".hidden.pdf"), b"%PDF-1.7 hidden").expect(".hidden.pdf");
        fs::create_dir(root.join("nested")).expect("nested");
        fs::write(root.join("nested/inner.pdf"), b"%PDF-1.7 inner").expect("inner.pdf");
        fs::create_dir(root.join("nested/deeper")).expect("deeper");
        fs::write(root.join("nested/deeper/deep.pdf"), b"%PDF-1.7 deep").expect("deep.pdf");
        fs::create_dir(root.join(".hidden-folder")).expect("hidden folder");
        fs::write(root.join(".hidden-folder/secret.pdf"), b"%PDF-1.7 secret").expect("secret.pdf");
        dir
    }

    #[test]
    fn folder_scan_collects_pdfs_in_deterministic_order_and_counts_skips() {
        let dir = scan_fixture_tree();

        let (name, outcome) = walk_folder_for_pdfs(dir.path());

        assert_eq!(name, file_name(dir.path()));
        assert_eq!(
            outcome
                .files
                .iter()
                .map(|file| file.relative.as_str())
                .collect::<Vec<_>>(),
            vec![
                "A.pdf",
                "b.pdf",
                "nested/deeper/deep.pdf",
                "nested/inner.pdf"
            ],
        );
        assert_eq!(
            outcome
                .files
                .iter()
                .map(|file| file.in_subfolder)
                .collect::<Vec<_>>(),
            vec![false, false, true, true],
        );
        // `.hidden.pdf` plus the whole `.hidden-folder` (never descended into).
        assert_eq!(outcome.skipped_hidden, 2);
        assert_eq!(outcome.skipped_non_pdf, 1);
        assert!(!outcome.truncated);
        assert_eq!(outcome.permission_failures, 0);
    }

    #[test]
    fn folder_scan_order_is_stable_across_runs() {
        let dir = scan_fixture_tree();

        let first = walk_folder_for_pdfs(dir.path()).1;
        let second = walk_folder_for_pdfs(dir.path()).1;

        assert_eq!(
            first
                .files
                .iter()
                .map(|file| file.relative.clone())
                .collect::<Vec<_>>(),
            second
                .files
                .iter()
                .map(|file| file.relative.clone())
                .collect::<Vec<_>>(),
        );
    }

    #[test]
    fn folder_scan_stops_at_the_ceiling_and_reports_truncation() {
        let dir = tempfile::tempdir().expect("temp dir");
        for index in 0..(MAX_FOLDER_SCAN_PDFS + 5) {
            fs::write(
                dir.path().join(format!("doc-{index:05}.pdf")),
                b"%PDF-1.7 tiny",
            )
            .expect("write pdf");
        }

        let outcome = walk_folder_for_pdfs(dir.path()).1;

        assert_eq!(outcome.files.len(), MAX_FOLDER_SCAN_PDFS);
        assert!(outcome.truncated);
    }

    #[cfg(unix)]
    #[test]
    fn folder_scan_never_follows_directory_links() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::create_dir(root.join("real")).expect("real");
        fs::write(root.join("real/kept.pdf"), b"%PDF-1.7 kept").expect("kept.pdf");
        let outside = tempfile::tempdir().expect("outside dir");
        fs::write(outside.path().join("escaped.pdf"), b"%PDF-1.7 escaped").expect("escaped.pdf");
        std::os::unix::fs::symlink(outside.path(), root.join("linked")).expect("dir symlink");
        // A self-referential link would be an infinite walk if links were followed.
        std::os::unix::fs::symlink(root, root.join("loop")).expect("loop symlink");

        let outcome = walk_folder_for_pdfs(root).1;

        assert_eq!(
            outcome
                .files
                .iter()
                .map(|file| file.relative.as_str())
                .collect::<Vec<_>>(),
            vec!["real/kept.pdf"],
        );
        assert_eq!(outcome.skipped_links, 2);
    }

    #[cfg(unix)]
    #[test]
    fn folder_scan_counts_unreadable_folders_instead_of_failing() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::write(root.join("readable.pdf"), b"%PDF-1.7 readable").expect("readable.pdf");
        let locked = root.join("locked");
        fs::create_dir(&locked).expect("locked dir");
        fs::write(locked.join("unreachable.pdf"), b"%PDF-1.7 nope").expect("unreachable.pdf");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock dir");

        let outcome = walk_folder_for_pdfs(root).1;

        // Running as root defeats the permission bits; skip rather than fail there.
        if outcome.permission_failures > 0 {
            assert_eq!(outcome.permission_failures, 1);
            assert_eq!(
                outcome.permission_failure_examples,
                vec!["locked".to_string()]
            );
        }
        assert_eq!(
            outcome
                .files
                .iter()
                .map(|file| file.relative.as_str())
                .collect::<Vec<_>>(),
            vec!["readable.pdf"],
        );

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("unlock dir");
    }

    #[test]
    fn folder_scans_are_one_shot_and_bounded() {
        let dir = tempfile::tempdir().expect("temp dir");
        let canonical_root = fs::canonicalize(dir.path()).expect("canonicalize temp dir");
        let scans = FolderScans::default();
        let mut tokens = Vec::new();
        for index in 0..(MAX_OUTSTANDING_FOLDER_SCANS + 1) {
            let summary = scans
                .insert(
                    format!("folder-{index}"),
                    canonical_root.clone(),
                    FolderWalkOutcome::default(),
                )
                .expect("insert scan");
            tokens.push(summary.token);
        }

        // The oldest scan was evicted to keep the outstanding set bounded.
        assert!(scans.take(&tokens[0]).is_err());
        let newest = tokens.last().expect("token");
        assert!(scans.take(newest).is_ok());
        // A claimed token is gone, so a claim can never be replayed.
        assert!(scans.take(newest).is_err());
    }

    #[test]
    fn folder_scan_summary_counts_top_level_and_subfolder_pdfs() {
        let dir = scan_fixture_tree();
        let canonical_root = fs::canonicalize(dir.path()).expect("canonicalize temp dir");
        let scans = FolderScans::default();
        let (name, outcome) = walk_folder_for_pdfs(dir.path());

        let summary = scans
            .insert(name, canonical_root, outcome)
            .expect("insert scan");

        assert_eq!(summary.total_pdfs, 4);
        assert_eq!(summary.top_level_pdfs, 2);
        assert_eq!(summary.subfolder_pdfs, 2);
        assert!(!summary.truncated);
    }

    /// Runs the scan stage over a fixture tree and parks the result, returning
    /// the scan store, its token, and the summary the UI would have shown.
    fn scanned_fixture(root: &Path) -> (FolderScans, String, FolderScanSummary) {
        let scans = FolderScans::default();
        let (folder_name, canonical_root, outcome) = scan_folder_tree(root).expect("scan folder");
        let summary = scans
            .insert(folder_name, canonical_root, outcome)
            .expect("insert scan");
        (scans, summary.token.clone(), summary)
    }

    fn claimed_names(claimed: &PickedPdfs) -> Vec<&str> {
        claimed
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect()
    }

    fn skipped_names(claimed: &PickedPdfs) -> Vec<&str> {
        claimed
            .skipped
            .iter()
            .map(|skipped| skipped.name.as_str())
            .collect()
    }

    /// The security split at the heart of the folder add: stage 1 scans and
    /// hands the UI counts, stage 2 mints grants. A grant is what lets the
    /// renderer touch a file, so scanning a folder the user has not confirmed
    /// must leave the grant table exactly as it found it.
    #[test]
    fn scanning_a_folder_issues_no_file_grants() {
        let dir = scan_fixture_tree();
        let file_grants = FileGrants::default();
        let directory_grants = DirectoryGrants::default();

        let (_scans, _token, summary) = scanned_fixture(dir.path());

        // The scan really did find files, so the empty grant table below is the
        // split working -- not the walk quietly finding nothing to grant.
        assert_eq!(summary.total_pdfs, 4);
        assert!(file_grants.granted_paths().is_empty());
        // Nor does picking a folder hand out authority over the folder itself.
        assert_eq!(directory_grants.outstanding(), 0);
    }

    /// The declined case: the user opens the confirm dialog and backs out. The
    /// token is never claimed, ages out of the bounded outstanding set, and
    /// leaves nothing readable behind.
    #[test]
    fn a_folder_scan_the_user_never_confirms_leaves_no_grants_behind() {
        let dir = scan_fixture_tree();
        let file_grants = FileGrants::default();
        let (scans, token, _summary) = scanned_fixture(dir.path());

        // Later scans push the declined one out of the outstanding set.
        for _ in 0..MAX_OUTSTANDING_FOLDER_SCANS {
            let (folder_name, canonical_root, outcome) =
                scan_folder_tree(dir.path()).expect("scan folder");
            scans
                .insert(folder_name, canonical_root, outcome)
                .expect("insert scan");
        }

        assert!(scans.take(&token).is_err());
        assert!(file_grants.granted_paths().is_empty());
    }

    /// The other half of the promise: grants do appear, but only once a claim
    /// succeeds, and each one resolves to the file it was minted for.
    #[test]
    fn claiming_a_folder_scan_is_what_mints_the_grants() {
        let dir = scan_fixture_tree();
        let file_grants = FileGrants::default();
        let directory_grants = DirectoryGrants::default();
        let (scans, token, _summary) = scanned_fixture(dir.path());
        assert!(file_grants.granted_paths().is_empty());

        let scan = scans.take(&token).expect("claim scan");
        let claimed = claim_scanned_pdfs(scan, true, &file_grants);

        assert_eq!(
            claimed_names(&claimed),
            vec!["A.pdf", "b.pdf", "deep.pdf", "inner.pdf"],
        );
        assert!(claimed.skipped.is_empty());
        assert_eq!(file_grants.granted_paths().len(), 4);
        for file in &claimed.files {
            let resolved = file_grants
                .resolve(&file.grant)
                .expect("claimed grant resolves");
            assert_eq!(file_name(&resolved), file.name);
            // Grants stay opaque handles, exactly as `pick_pdfs_for_add`'s do.
            assert!(!file.grant.contains(&file.name));
        }
        // A confirmed claim still grants files one by one, never the folder.
        assert_eq!(directory_grants.outstanding(), 0);
    }

    /// A claim carries the scope the user confirmed. Confirming "this folder
    /// only" must not quietly grant the subfolder PDFs the summary counted.
    #[test]
    fn claiming_only_the_top_level_grants_nothing_in_the_subfolders() {
        let dir = scan_fixture_tree();
        let file_grants = FileGrants::default();
        let (scans, token, summary) = scanned_fixture(dir.path());
        assert_eq!(summary.subfolder_pdfs, 2);

        let scan = scans.take(&token).expect("claim scan");
        let claimed = claim_scanned_pdfs(scan, false, &file_grants);

        assert_eq!(claimed_names(&claimed), vec!["A.pdf", "b.pdf"]);
        let mut expected = vec![dir.path().join("A.pdf"), dir.path().join("b.pdf")];
        expected.sort();
        assert_eq!(file_grants.granted_paths(), expected);
    }

    /// A claim grants by scope, not on the scan's word: a recorded path that
    /// resolves outside the folder the user approved is skipped and never
    /// granted. Portable stand-in for the symlink-escape races the unix tests
    /// above drive through `revalidate_scanned_pdf_for_claim`.
    #[test]
    fn claiming_never_grants_a_path_outside_the_scanned_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let inside = dir.path().join("inside.pdf");
        fs::write(&inside, b"%PDF-1.7 inside").expect("inside.pdf");
        let outside_dir = tempfile::tempdir().expect("outside dir");
        let outside = outside_dir.path().join("outside.pdf");
        fs::write(&outside, b"%PDF-1.7 outside").expect("outside.pdf");
        let file_grants = FileGrants::default();

        let scan = FolderScan {
            files: vec![
                ScannedPdf {
                    path: inside.clone(),
                    relative: "inside.pdf".to_string(),
                    in_subfolder: false,
                },
                ScannedPdf {
                    path: outside.clone(),
                    relative: "outside.pdf".to_string(),
                    in_subfolder: false,
                },
            ],
            canonical_root: fs::canonicalize(dir.path()).expect("canonicalize root"),
        };

        let claimed = claim_scanned_pdfs(scan, true, &file_grants);

        assert_eq!(claimed_names(&claimed), vec!["inside.pdf"]);
        assert_eq!(skipped_names(&claimed), vec!["outside.pdf"]);
        assert_eq!(claimed.skipped[0].message, FOLDER_SCAN_CLAIM_UNSAFE_ERROR);
        assert_eq!(file_grants.granted_paths(), vec![inside]);
    }

    /// The scan-time ceiling is a grant ceiling too. A folder holding more PDFs
    /// than the cap can never mint more than the cap's worth of grants, however
    /// the user confirms it -- which is the point of stopping the walk rather
    /// than walking a whole drive.
    #[test]
    fn a_truncated_scan_can_never_grant_more_than_the_ceiling() {
        let dir = tempfile::tempdir().expect("temp dir");
        for index in 0..(MAX_FOLDER_SCAN_PDFS + 5) {
            fs::write(
                dir.path().join(format!("doc-{index:05}.pdf")),
                b"%PDF-1.7 tiny",
            )
            .expect("write pdf");
        }
        let file_grants = FileGrants::default();
        let (scans, token, summary) = scanned_fixture(dir.path());

        assert!(summary.truncated);
        assert!(file_grants.granted_paths().is_empty());

        let scan = scans.take(&token).expect("claim scan");
        let claimed = claim_scanned_pdfs(scan, true, &file_grants);

        assert_eq!(claimed.files.len(), MAX_FOLDER_SCAN_PDFS);
        assert_eq!(file_grants.granted_paths().len(), MAX_FOLDER_SCAN_PDFS);
    }

    /// The scan refuses to follow links out of the chosen folder, so the link
    /// target is never even a candidate for a grant. Asserted end to end here:
    /// scan the folder, claim everything, and the escaped file is absent from
    /// the grant table.
    #[cfg(unix)]
    #[test]
    fn claiming_everything_grants_nothing_a_link_pointed_outside_the_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::write(root.join("kept.pdf"), b"%PDF-1.7 kept").expect("kept.pdf");
        let outside = tempfile::tempdir().expect("outside dir");
        let escaped = outside.path().join("escaped.pdf");
        fs::write(&escaped, b"%PDF-1.7 escaped").expect("escaped.pdf");
        std::os::unix::fs::symlink(outside.path(), root.join("linked")).expect("dir symlink");
        let file_grants = FileGrants::default();

        let (scans, token, summary) = scanned_fixture(root);
        assert_eq!(summary.skipped_links, 1);

        let scan = scans.take(&token).expect("claim scan");
        let claimed = claim_scanned_pdfs(scan, true, &file_grants);

        assert_eq!(claimed_names(&claimed), vec!["kept.pdf"]);
        assert_eq!(file_grants.granted_paths(), vec![root.join("kept.pdf")]);
    }

    /// The TOCTOU case at the grant layer: a file swapped for an escaping
    /// symlink between the scan and the confirm is skipped, its siblings are
    /// still granted, and nothing in the grant table points outside the folder.
    #[cfg(unix)]
    #[test]
    fn claiming_issues_no_grant_for_a_file_swapped_for_an_escaping_symlink() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::write(root.join("kept.pdf"), b"%PDF-1.7 kept").expect("kept.pdf");
        fs::write(root.join("swapped.pdf"), b"%PDF-1.7 original").expect("swapped.pdf");
        let file_grants = FileGrants::default();
        let (scans, token, _summary) = scanned_fixture(root);

        let outside = tempfile::tempdir().expect("outside dir");
        let secret = outside.path().join("secret.pdf");
        fs::write(&secret, b"%PDF-1.7 secret").expect("secret.pdf");
        fs::remove_file(root.join("swapped.pdf")).expect("remove original");
        std::os::unix::fs::symlink(&secret, root.join("swapped.pdf")).expect("swap for symlink");

        let scan = scans.take(&token).expect("claim scan");
        let claimed = claim_scanned_pdfs(scan, true, &file_grants);

        assert_eq!(claimed_names(&claimed), vec!["kept.pdf"]);
        assert_eq!(skipped_names(&claimed), vec!["swapped.pdf"]);
        assert_eq!(file_grants.granted_paths(), vec![root.join("kept.pdf")]);
    }

    /// Covers the scan->claim TOCTOU window directly: `claim_folder_scan`
    /// grants paths the scan recorded, so if something changes between the
    /// scan and the confirm, `revalidate_scanned_pdf_for_claim` (the function
    /// `claim_folder_scan` calls per file) must catch it -- never a fresh
    /// `fs::metadata` that would just follow the swap.
    #[cfg(unix)]
    #[test]
    fn claim_skips_a_file_swapped_for_an_escaping_symlink_but_still_grants_its_siblings() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::write(root.join("kept.pdf"), b"%PDF-1.7 kept").expect("kept.pdf");
        fs::write(root.join("swapped.pdf"), b"%PDF-1.7 original").expect("swapped.pdf");
        let canonical_root = fs::canonicalize(root).expect("canonicalize root");

        let outside = tempfile::tempdir().expect("outside dir");
        let secret = outside.path().join("secret.pdf");
        fs::write(&secret, b"%PDF-1.7 secret").expect("secret.pdf");

        // Simulate the race: after the scan recorded `swapped.pdf` as a plain
        // file, something replaced it with a symlink pointing outside the
        // folder the user approved, before the claim ran.
        fs::remove_file(root.join("swapped.pdf")).expect("remove original");
        std::os::unix::fs::symlink(&secret, root.join("swapped.pdf")).expect("swap for symlink");

        assert!(
            revalidate_scanned_pdf_for_claim(&root.join("swapped.pdf"), &canonical_root).is_err()
        );
        // The swap must not take down the rest of the claim -- an untouched
        // sibling in the same folder still grants normally.
        assert!(revalidate_scanned_pdf_for_claim(&root.join("kept.pdf"), &canonical_root).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn claim_rejects_a_file_reached_through_an_ancestor_directory_swapped_for_a_symlink() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        fs::create_dir(root.join("nested")).expect("nested");
        fs::write(root.join("nested/inner.pdf"), b"%PDF-1.7 inner").expect("inner.pdf");
        let canonical_root = fs::canonicalize(root).expect("canonicalize root");

        let outside = tempfile::tempdir().expect("outside dir");
        fs::create_dir(outside.path().join("nested")).expect("outside nested");
        fs::write(outside.path().join("nested/inner.pdf"), b"%PDF-1.7 escaped")
            .expect("escaped.pdf");

        // Simulate the race: `nested/` itself gets replaced with a symlink to
        // a directory outside the approved folder, after the scan walked the
        // real `nested/inner.pdf` but before the claim ran.
        // `symlink_metadata` on the full scanned path still resolves straight
        // through this -- only the leaf component is left unfollowed, and the
        // leaf itself is a plain file -- so the leaf-level link check alone
        // would miss it. Canonicalizing and checking containment is what
        // catches an ancestor-level swap.
        fs::remove_dir_all(root.join("nested")).expect("remove nested");
        std::os::unix::fs::symlink(outside.path().join("nested"), root.join("nested"))
            .expect("swap ancestor for symlink");

        assert!(
            revalidate_scanned_pdf_for_claim(&root.join("nested/inner.pdf"), &canonical_root)
                .is_err()
        );
    }

    #[test]
    fn docx_batch_preparation_progress_is_neutral_about_word_launch() {
        let payload = DocxConvertProgressPayload {
            index: 1,
            total: 2,
            file: "example.docx".to_string(),
            phase: DOCX_CONVERT_PREPARING_PHASE.to_string(),
        };

        let value = serde_json::to_value(payload).expect("serialize progress event");
        assert_eq!(value["phase"], "preparing");
        assert_ne!(value["phase"], "startingWord");
    }

    #[test]
    fn file_grants_resolve_only_shell_owned_paths() {
        let grants = FileGrants::default();
        let path = PathBuf::from("/tmp/case.pdf");

        let grant = grants.grant(path.clone()).expect("grant should be issued");

        assert_eq!(grants.resolve(&grant).expect("grant should resolve"), path);
        assert!(!grant.contains("case.pdf"));
        assert!(grants.resolve("/tmp/case.pdf").is_err());
    }

    #[test]
    fn grants_snapshot_existing_files_and_serve_ranged_reads() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        std::fs::File::create(&path)
            .expect("create")
            .write_all(b"0123456789")
            .expect("write");

        let grants = FileGrants::default();
        let grant = grants.grant(path.clone()).expect("grant");
        let entry = grants.resolve_entry(&grant).expect("entry");
        let snapshot = entry.snapshot.expect("existing files get a snapshot");

        let bytes = read_file_range(&entry.path, &snapshot, 4, 3, 1024).expect("range");
        assert_eq!(bytes, b"456");
    }

    #[test]
    fn save_as_refuses_any_excluded_source_identity() {
        let dir = tempfile::tempdir().expect("temp dir");
        let protected_source = dir.path().join("protected-source.pdf");
        let current_source = dir.path().join("current-source.pdf");
        let allowed = dir.path().join("unlocked-copy.pdf");
        fs::write(&protected_source, b"protected").expect("protected source");
        fs::write(&current_source, b"current").expect("current source");
        let excluded = vec![protected_source.clone(), current_source.clone()];

        assert!(refuse_excluded_save_destination(&excluded, &protected_source).is_err());
        assert!(refuse_excluded_save_destination(&excluded, &current_source).is_err());
        assert!(refuse_excluded_save_destination(&excluded, &allowed).is_ok());
    }

    #[test]
    fn grants_for_missing_files_carry_no_snapshot() {
        let grants = FileGrants::default();
        let grant = grants
            .grant(PathBuf::from("/definitely/not/present.pdf"))
            .expect("grant");

        // Path still resolves (save flows need it) but there is no drift
        // baseline, so ranged reads must be refused upstream.
        let entry = grants.resolve_entry(&grant).expect("entry");
        assert!(entry.snapshot.is_none());
    }

    #[test]
    fn startup_pdf_arg_accepts_first_readable_pdf() {
        let dir = tempfile::tempdir().expect("temp dir");
        let pdf = dir.path().join("case.PDF");
        fs::write(&pdf, b"%PDF-1.7").expect("write pdf");
        let ignored = dir.path().join("notes.txt");
        fs::write(&ignored, b"not a pdf").expect("write text");

        let (paths, diagnostics) = startup_pdf_args_from_args(vec![ignored, pdf.clone()]);

        assert_eq!(paths, vec![pdf]);
        assert_eq!(diagnostics.len(), 1);
    }

    #[test]
    fn startup_pdf_arg_ignores_bad_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let missing = dir.path().join("missing.pdf");

        let (paths, diagnostics) = startup_pdf_args_from_args(vec![missing]);

        assert!(paths.is_empty());
        assert_eq!(diagnostics.len(), 1);
    }

    #[test]
    fn startup_pdf_queue_preserves_finder_order() {
        let queue = StartupPdf::default();
        let opened = |name: &str| OpenedPdf {
            name: name.to_string(),
            file_grant: format!("grant-{name}"),
            size_bytes: 1,
            bytes_token: None,
            threshold_bytes: 2,
        };

        queue.push(opened("first.pdf")).expect("queue first");
        queue.push(opened("second.pdf")).expect("queue second");

        assert_eq!(queue.take().expect("take first").unwrap().name, "first.pdf");
        assert_eq!(
            queue.take().expect("take second").unwrap().name,
            "second.pdf"
        );
        assert!(queue.take().expect("take empty").is_none());
    }

    #[test]
    fn startup_pdf_args_queue_every_valid_pdf() {
        let dir = tempfile::tempdir().expect("temp dir");
        let first = dir.path().join("first.pdf");
        let second = dir.path().join("second.PDF");
        fs::write(&first, b"%PDF-1.7").expect("write first");
        fs::write(&second, b"%PDF-1.7").expect("write second");

        let (paths, diagnostics) = startup_pdf_args_from_args(vec![first.clone(), second.clone()]);

        assert_eq!(paths, vec![first, second]);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn windows_menu_keeps_existing_file_commands() {
        assert_eq!(
            native_menu_policy(NativeMenuPlatform::Windows),
            NativeMenuPolicy {
                app_menu: false,
                file_has_app_commands: true,
                native_edit_items: false,
                window_menu: false,
                fit_accelerator: "CmdOrCtrl+1",
            }
        );
    }

    #[test]
    fn macos_menu_uses_application_and_window_sections() {
        assert_eq!(
            native_menu_policy(NativeMenuPlatform::MacOs),
            NativeMenuPolicy {
                app_menu: true,
                file_has_app_commands: false,
                native_edit_items: true,
                window_menu: true,
                fit_accelerator: "CmdOrCtrl+0",
            }
        );
    }

    #[test]
    fn native_menu_enabled_state_tracks_the_focused_document() {
        let empty = HashMap::from(native_menu_enabled_state(NativeMenuState::default()));
        assert!(empty.values().all(|enabled| !enabled));

        let document = HashMap::from(native_menu_enabled_state(NativeMenuState {
            has_document: true,
            can_undo: false,
            word_available: false,
        }));
        assert!(document["file:save"]);
        assert!(!document["file:export-docx"]);
        assert!(!document["file:import-docx"]);
        assert!(!document["edit:undo"]);

        let document_with_word_and_undo =
            HashMap::from(native_menu_enabled_state(NativeMenuState {
                has_document: true,
                can_undo: true,
                word_available: true,
            }));
        assert!(document_with_word_and_undo["file:export-docx"]);
        assert!(document_with_word_and_undo["file:import-docx"]);
        assert!(document_with_word_and_undo["edit:undo"]);
        assert!(document_with_word_and_undo["view:fit"]);
    }

    #[test]
    fn main_document_arg_stays_pdf_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let docx = dir.path().join("source.docx");
        fs::write(&docx, b"not a real docx").expect("write docx");

        let error = validate_pdf_file_arg(&docx).expect_err("DOCX is not a main-document input");

        assert_eq!(error, "Selected file is not a PDF");
    }

    #[test]
    fn add_picker_extension_gate_accepts_pdf_and_docx_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let pdf = dir.path().join("case.PDF");
        let docx = dir.path().join("exhibit.DOCX");
        let txt = dir.path().join("notes.txt");

        assert!(require_pdf_or_docx_extension(&pdf).is_ok());
        assert!(require_pdf_or_docx_extension(&docx).is_ok());
        assert_eq!(
            require_pdf_or_docx_extension(&txt).expect_err("text should be rejected"),
            "Selected file is not a PDF or Word document",
        );
    }

    #[test]
    fn open_in_new_window_rejects_non_pdf_without_spawning() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.txt");
        fs::write(&path, b"not a pdf").expect("write text");
        let mut spawned = false;

        let error = open_in_new_window_path_with(&path, |_| {
            spawned = true;
            Ok(())
        })
        .expect_err("non-PDF should be rejected");

        assert_eq!(error, "Selected file is not a PDF");
        assert!(!spawned);
    }

    #[test]
    fn open_in_new_window_rejects_missing_pdf_without_spawning() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("missing.pdf");
        let mut spawned = false;

        let error = open_in_new_window_path_with(&path, |_| {
            spawned = true;
            Ok(())
        })
        .expect_err("missing PDF should be rejected");

        assert!(error.contains("Could not inspect PDF"));
        assert!(!spawned);
    }

    #[test]
    fn open_in_new_window_spawns_readable_pdf() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        fs::write(&path, b"%PDF-1.7").expect("write pdf");
        let mut spawned_path: Option<PathBuf> = None;

        open_in_new_window_path_with(&path, |path| {
            spawned_path = Some(path.to_path_buf());
            Ok(())
        })
        .expect("readable PDF should spawn");

        assert_eq!(spawned_path, Some(path));
    }

    #[test]
    fn json_pdf_bytes_decodes_number_array_fallback() {
        // The `postMessage` IPC fallback delivers bytes as a JSON number array.
        let value = serde_json::json!([37, 80, 68, 70]); // "%PDF"
        assert_eq!(json_pdf_bytes(&value).expect("decode"), b"%PDF");
    }

    #[test]
    fn json_pdf_bytes_rejects_non_array_and_out_of_range_values() {
        assert!(json_pdf_bytes(&serde_json::json!("not-an-array")).is_err());
        assert!(json_pdf_bytes(&serde_json::json!([256])).is_err());
        assert!(json_pdf_bytes(&serde_json::json!([-1])).is_err());
        assert!(json_pdf_bytes(&serde_json::json!([1, "x", 3])).is_err());
    }

    #[test]
    fn dropped_upload_finish_grants_temp_pdf_with_original_bytes() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();
        let grants = FileGrants::default();
        let bytes = b"%PDF-1.7\nbody";
        let token = uploads
            .begin_upload(root.path(), bytes.len() as u64, "case.pdf")
            .expect("begin");

        uploads
            .append_upload(&token, &bytes[..5])
            .expect("append a");
        uploads
            .append_upload(&token, &bytes[5..])
            .expect("append b");
        let opened = uploads
            .finish_upload(&token, root.path(), &grants)
            .expect("finish");

        assert_eq!(opened.name, "case.pdf");
        assert_eq!(opened.size_bytes, bytes.len() as u64);
        assert!(opened.bytes_token.is_none());
        let entry = grants
            .resolve_entry(&opened.file_grant)
            .expect("grant resolves");
        assert_eq!(fs::read(&entry.path).expect("read temp"), bytes);
        let root = fs::canonicalize(root.path()).expect("canonical root");
        let path = fs::canonicalize(entry.path).expect("canonical path");
        assert_eq!(path.parent().and_then(Path::parent), Some(root.as_path()));
    }

    // The temp-file backing lifecycle: a derived / in-memory document is staged
    // to a temp file through the SAME chunked upload path the UI uses
    // (`materializePdfBytesGrant` → `dropped_pdf_*`), then that temp is deleted
    // on close / mutation / Save As exactly as `path_op_release_output` does
    // (drop the grant + `remove_dir_all` the per-op `<uuid>` dir). This proves
    // the backing is both created AND released — i.e. no temp-file leak — in CI.
    #[test]
    fn temp_backing_stage_then_release_deletes_the_temp_file_with_no_leak() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();
        let grants = FileGrants::default();
        let bytes = b"%PDF-1.7\nderived working copy body\n";

        let token = uploads
            .begin_upload(root.path(), bytes.len() as u64, "derived.pdf")
            .expect("begin");
        uploads
            .append_upload(&token, &bytes[..8])
            .expect("append a");
        uploads
            .append_upload(&token, &bytes[8..])
            .expect("append b");
        let opened = uploads
            .finish_upload(&token, root.path(), &grants)
            .expect("finish");

        // The staged temp file exists on disk, resolvable via the grant the
        // document carries as its `tempBackingGrant`.
        let entry = grants
            .resolve_entry(&opened.file_grant)
            .expect("grant resolves");
        let staged_path = entry.path.clone();
        assert!(staged_path.exists(), "staged temp file should exist");

        // It lives directly under the path-ops root (<root>/<uuid>/name.pdf), so
        // it is a releasable per-op output — the exact condition
        // `releasable_output_dir` gates the delete on.
        let canonical_root = fs::canonicalize(root.path()).expect("canonical root");
        let per_op_dir = staged_path.parent().expect("per-op dir").to_path_buf();
        assert_eq!(
            per_op_dir.parent(),
            Some(canonical_root.as_path()),
            "staged temp must sit directly under the path-ops root"
        );

        // Release the backing through the REAL release path — the shared core
        // of `path_op_release_output` (resolve grant → releasable-output gate →
        // drop grant → delete the per-op dir), not a reproduction of it. A
        // regression in the root resolution or the gate would fail here.
        crate::path_ops::release_output_grant(&grants, &opened.file_grant, &canonical_root)
            .expect("release the staged backing");

        // No leak: the temp file and its dir are gone, and the grant is dead.
        assert!(!staged_path.exists(), "released temp file must be deleted");
        assert!(!per_op_dir.exists(), "released per-op dir must be deleted");
        assert!(
            grants.resolve_entry(&opened.file_grant).is_err(),
            "released grant must no longer resolve"
        );
    }

    // The release gate must NEVER delete a user's own file — only a per-op temp
    // output directly under the path-ops root. A grant to a file elsewhere is
    // refused and the file is left untouched.
    #[test]
    fn release_output_grant_refuses_a_grant_outside_the_ops_root() {
        let root = tempfile::tempdir().expect("root");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let users_own = elsewhere.path().join("users-own.pdf");
        fs::write(&users_own, b"%PDF-1.7\nthe user's own file\n").expect("write");

        let grants = FileGrants::default();
        let grant = grants.grant(users_own.clone()).expect("grant");
        let canonical_root = fs::canonicalize(root.path()).expect("root");

        let error = crate::path_ops::release_output_grant(&grants, &grant, &canonical_root)
            .expect_err("a non-output grant must be refused");
        assert_eq!(error.code, "INVALID_INPUT");
        assert!(
            users_own.exists(),
            "a user's own file must never be deleted by a release"
        );
    }

    #[test]
    fn dropped_upload_append_rejects_unknown_token_and_declared_size_overflow() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();

        assert!(uploads.append_upload("missing", b"%PDF").is_err());

        let token = uploads
            .begin_upload(root.path(), 3, "case.pdf")
            .expect("begin");
        uploads.append_upload(&token, b"%P").expect("append");
        assert!(uploads.append_upload(&token, b"DF").is_err());
        uploads.abort_upload(&token).expect("abort");
    }

    #[test]
    fn dropped_upload_finish_rejects_incomplete_upload_and_releases_the_slot() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();
        let grants = FileGrants::default();
        let token = uploads
            .begin_upload(root.path(), 8, "case.pdf")
            .expect("begin");
        let temp_dir = uploads
            .upload_temp_dir(&token)
            .expect("upload temp dir recorded");

        uploads.append_upload(&token, b"%PDF").expect("append");

        let error = match uploads.finish_upload(&token, root.path(), &grants) {
            Ok(_) => panic!("finish should reject incomplete upload"),
            Err(error) => error,
        };
        assert!(error.contains("incomplete"));
        // The failed finish must free its in-flight slot and staging dir —
        // it used to pin one of the MAX_IN_FLIGHT_DROPPED_UPLOADS slots (and
        // leak the temp file) until restart.
        assert!(uploads.upload_temp_dir(&token).is_none());
        assert!(!temp_dir.exists());
        // The token is fully consumed, so a late abort has nothing to do.
        assert!(uploads.abort_upload(&token).is_err());
    }

    #[test]
    fn dropped_upload_failed_finish_frees_a_slot_for_a_new_upload() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();
        let grants = FileGrants::default();
        let mut tokens = Vec::new();
        for index in 0..MAX_IN_FLIGHT_DROPPED_UPLOADS {
            tokens.push(
                uploads
                    .begin_upload(root.path(), 8, &format!("case-{index}.pdf"))
                    .expect("begin"),
            );
        }
        assert!(uploads
            .begin_upload(root.path(), 8, "case-full.pdf")
            .is_err());

        // Fail one finish (incomplete bytes) — its slot must become available.
        assert!(uploads
            .finish_upload(&tokens[0], root.path(), &grants)
            .is_err());
        uploads
            .begin_upload(root.path(), 8, "case-freed.pdf")
            .expect("slot freed by failed finish");
    }

    #[test]
    fn dropped_upload_abort_deletes_temp_dir() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();
        let token = uploads
            .begin_upload(root.path(), 4, "case.pdf")
            .expect("begin");
        let temp_dir = uploads
            .upload_temp_dir(&token)
            .expect("upload temp dir recorded");

        assert!(temp_dir.exists());
        uploads.abort_upload(&token).expect("abort");
        assert!(!temp_dir.exists());
    }

    #[test]
    fn dropped_upload_sanitizes_messy_non_pdf_filename() {
        let root = tempfile::tempdir().expect("temp dir");
        let uploads = DroppedUploads::default();
        let grants = FileGrants::default();
        let token = uploads
            .begin_upload(root.path(), 0, "../nested\\case:part.txt")
            .expect("begin");

        let opened = uploads
            .finish_upload(&token, root.path(), &grants)
            .expect("finish");

        assert_eq!(opened.name, "_nested_case_part.txt.pdf");
        assert!(grants
            .resolve_entry(&opened.file_grant)
            .expect("grant")
            .path
            .ends_with("_nested_case_part.txt.pdf"));
    }

    #[test]
    fn output_file_name_sanitization_blocks_path_traversal() {
        assert_eq!(
            sanitize_pdf_file_name("../nested\\case:part"),
            "_nested_case_part.pdf"
        );
        assert_eq!(sanitize_pdf_file_name(""), "Untitled.pdf");
        assert_eq!(sanitize_pdf_file_name("already.pdf"), "already.pdf");
    }

    #[test]
    fn directory_saves_suffix_collisions_without_overwriting() {
        let dir = tempfile::tempdir().expect("temp dir");
        let existing = dir.path().join("case.pdf");
        fs::write(&existing, b"existing").expect("write existing");

        let path = write_pdf_bytes_into_directory_path(dir.path(), "case.pdf", b"new")
            .expect("write suffixed");

        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("case (2).pdf")
        );
        assert_eq!(fs::read(existing).expect("read existing"), b"existing");
        assert_eq!(fs::read(path).expect("read suffixed"), b"new");
    }

    #[test]
    fn directory_copy_uses_sanitized_name_and_preserves_source() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        fs::write(&source, b"source bytes").expect("write source");
        let grants = FileGrants::default();
        let grant = grants.grant(source.clone()).expect("grant");
        let entry = grants.resolve_entry(&grant).expect("entry");

        let path =
            copy_pdf_grant_into_directory(&entry, dir.path(), "../copy").expect("copy into dir");

        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("_copy.pdf")
        );
        assert_eq!(fs::read(source).expect("read source"), b"source bytes");
        assert_eq!(fs::read(path).expect("read copied"), b"source bytes");
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        fs::write(&path, b"old pdf bytes").expect("write original");

        atomic_write_file(&path, b"new pdf bytes").expect("atomic write");

        assert_eq!(fs::read(&path).expect("read replaced"), b"new pdf bytes");
    }

    #[test]
    fn atomic_copy_replaces_destination_without_changing_source() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let destination = dir.path().join("destination.pdf");
        fs::write(&source, b"source pdf bytes").expect("write source");
        fs::write(&destination, b"old destination bytes").expect("write destination");

        atomic_copy_file(&source, &destination).expect("atomic copy");

        assert_eq!(fs::read(&source).expect("read source"), b"source pdf bytes");
        assert_eq!(
            fs::read(&destination).expect("read destination"),
            b"source pdf bytes"
        );
    }

    #[test]
    fn grant_copy_refuses_drift_and_leaves_destination_intact() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let destination = dir.path().join("destination.pdf");
        fs::write(&source, b"opened bytes").expect("write source");
        fs::write(&destination, b"existing destination").expect("write destination");
        let grants = FileGrants::default();
        let grant = grants
            .grant(source.clone())
            .expect("grant should be issued");
        fs::write(&source, b"changed externally after open").expect("external edit");

        let entry = grants.resolve_entry(&grant).expect("entry");
        let error = atomic_copy_grant_if_unchanged(&entry, &destination)
            .expect_err("drift should be refused");

        assert_eq!(error, "This file changed on disk — reopen it.");
        assert_eq!(
            fs::read(&destination).expect("read destination"),
            b"existing destination"
        );
    }

    #[test]
    fn grant_write_replaces_unchanged_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        fs::write(&path, b"opened bytes").expect("write original");
        let grants = FileGrants::default();
        let grant = grants.grant(path.clone()).expect("grant should be issued");
        let entry = grants.resolve_entry(&grant).expect("entry");

        atomic_write_grant_if_unchanged(&entry, b"saved bytes").expect("save unchanged grant");

        assert_eq!(fs::read(&path).expect("read saved"), b"saved bytes");
    }

    #[test]
    fn transient_save_io_retries_permission_locks_then_succeeds() {
        let mut attempts = 0;

        retry_transient_save_io(5, Duration::ZERO, || {
            attempts += 1;
            if attempts < 3 {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "simulated sharing lock",
                ))
            } else {
                Ok(())
            }
        })
        .expect("transient lock should be retried");

        assert_eq!(attempts, 3);
    }

    #[test]
    fn transient_save_io_does_not_retry_non_transient_failures() {
        let mut attempts = 0;

        let error = retry_transient_save_io(5, Duration::ZERO, || {
            attempts += 1;
            Err::<(), _>(io::Error::new(
                io::ErrorKind::NotFound,
                "source disappeared",
            ))
        })
        .expect_err("a missing source is not transient");

        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(attempts, 1);
    }

    #[test]
    fn save_io_diagnostics_name_stage_and_kind_without_raw_details() {
        let error = io::Error::new(
            io::ErrorKind::PermissionDenied,
            r"C:\Users\Example\Client Matter\sealed.pdf",
        );

        let message = save_pdf_io_error("stage-original", &error);

        assert!(message.starts_with(SAVE_PDF_ERROR));
        assert!(message.contains("stage=stage-original"));
        assert!(message.contains("kind=PermissionDenied"));
        assert!(!message.contains("Client Matter"));
        assert!(!message.contains("sealed.pdf"));
    }

    #[test]
    fn save_backup_cleanup_removes_file_and_tolerates_missing_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let backup = dir.path().join(".case.pdf.123.abc.raio-save-backup");
        fs::write(&backup, b"backup bytes").expect("write backup");

        remove_save_backup_best_effort(backup.clone());
        assert!(!backup.exists());

        // A backup that is already gone must not spawn retries or panic.
        remove_save_backup_best_effort(dir.path().join("never-existed.raio-save-backup"));
    }

    #[test]
    fn grant_write_refuses_drift_and_restores_current_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        fs::write(&path, b"opened bytes").expect("write original");
        let grants = FileGrants::default();
        let grant = grants.grant(path.clone()).expect("grant should be issued");
        fs::write(&path, b"changed externally after open").expect("external edit");
        let entry = grants.resolve_entry(&grant).expect("entry");

        let error = atomic_write_grant_if_unchanged(&entry, b"saved bytes")
            .expect_err("drift should be refused");

        assert_eq!(error, "This file changed on disk — reopen it.");
        assert_eq!(
            fs::read(&path).expect("read restored"),
            b"changed externally after open"
        );
    }

    #[cfg(unix)]
    #[test]
    fn grant_write_through_symlink_preserves_link_and_updates_target() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("target.pdf");
        let link = dir.path().join("link.pdf");
        fs::write(&target, b"opened target bytes").expect("write target");
        symlink(&target, &link).expect("symlink");
        let grants = FileGrants::default();
        let grant = grants.grant(link.clone()).expect("grant should be issued");
        let entry = grants.resolve_entry(&grant).expect("entry");

        atomic_write_grant_if_unchanged(&entry, b"saved target bytes")
            .expect("save through symlink");

        assert_eq!(fs::read_link(&link).expect("link preserved"), target);
        assert_eq!(
            fs::read(&target).expect("read target"),
            b"saved target bytes"
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_respects_restrictive_umask_for_new_files() {
        if std::env::var("RAIOPDF_UMASK_CHILD").as_deref() == Ok("1") {
            atomic_write_respects_restrictive_umask_child();
            return;
        }

        let output = std::process::Command::new(std::env::current_exe().expect("current exe"))
            .env("RAIOPDF_UMASK_CHILD", "1")
            .arg("--exact")
            .arg("tests::atomic_write_respects_restrictive_umask_for_new_files")
            .arg("--nocapture")
            .output()
            .expect("spawn umask child");

        assert!(
            output.status.success(),
            "child failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(unix)]
    fn atomic_write_respects_restrictive_umask_child() {
        use std::os::unix::fs::PermissionsExt;

        unsafe extern "C" {
            fn umask(mask: u32) -> u32;
        }

        struct UmaskGuard(u32);

        impl Drop for UmaskGuard {
            fn drop(&mut self) {
                unsafe {
                    umask(self.0);
                }
            }
        }

        let _guard = UmaskGuard(unsafe { umask(0o077) });
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("new.pdf");

        atomic_write_file(&path, b"new pdf bytes").expect("atomic write");

        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_preserves_existing_destination_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        fs::write(&path, b"old pdf bytes").expect("write original");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("set mode");

        atomic_write_file(&path, b"new pdf bytes").expect("atomic write");

        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_copy_preserves_existing_destination_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let destination = dir.path().join("destination.pdf");
        fs::write(&source, b"source pdf bytes").expect("write source");
        fs::write(&destination, b"old destination bytes").expect("write destination");
        fs::set_permissions(&destination, fs::Permissions::from_mode(0o640)).expect("set mode");

        atomic_copy_file(&source, &destination).expect("atomic copy");

        let mode = fs::metadata(&destination)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_copy_uses_source_permissions_for_new_destination() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source.pdf");
        let destination = dir.path().join("destination.pdf");
        fs::write(&source, b"source pdf bytes").expect("write source");
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).expect("set mode");

        atomic_copy_file(&source, &destination).expect("atomic copy");

        let mode = fs::metadata(&destination)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[test]
    fn in_place_save_refuses_a_drifted_grant() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("case.pdf");
        fs::write(&path, b"opened bytes").expect("write original");
        let grants = FileGrants::default();
        let grant = grants.grant(path.clone()).expect("grant should be issued");
        fs::write(&path, b"changed externally after open").expect("external edit");

        let entry = grants
            .resolve_entry(&grant)
            .expect("grant should resolve to entry");
        let error = ensure_grant_file_unchanged(&entry).expect_err("drift should be refused");

        assert_eq!(error, "This file changed on disk — reopen it.");
    }
}
