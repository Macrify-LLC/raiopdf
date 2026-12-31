import { useEffect, useMemo, useState, type FormEvent, type ReactNode } from "react";
import type {
  PdfBatesStampOptions,
  PdfCompressOptions,
  PdfPageNumbersOptions,
  PdfSanitizeRemovedItem,
  PdfStampPlacement,
  PdfWatermarkOptions,
} from "@raiopdf/engine-api";
import type { OcrUiState } from "../App";
import { describePendingEdit, excerpt, isTextMarkupTool, type PendingEdit } from "../lib/edits";
import type { PdfMetadataSummary, SensitiveHit } from "../lib/legalTools";
import { formatDefaultRange, parsePageRanges } from "../lib/pageRanges";
import { runtimePlatform } from "../lib/runtimePlatform";
import { readUiPreferences, writeUiPreferences } from "../lib/uiPreferences";
import {
  EDIT_DIALOG_TOOLS,
  HELP_ONLY_TOOL_ENTRIES,
  LEGAL_TOOLS,
  organizeToolsForPlatform,
  TOOL_PANEL_ANNOTATE_TOOLS,
  TOOL_PANEL_EDIT_TOOLS,
  type EditDialogToolId,
  type LegalToolId,
  type OrganizeToolId,
} from "../lib/toolRegistry";
import {
  BatchCleanupIcon,
  BatesIcon,
  BoltIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  CombineExhibitsIcon,
  CommentIcon,
  CompressIcon,
  CropIcon,
  DocPropertiesIcon,
  DrawIcon,
  EditIcon,
  EllipseIcon,
  ExhibitStampIcon,
  HelpIcon,
  HighlightIcon,
  ImageIcon,
  InsertIcon,
  InsertImageIcon,
  LineIcon,
  LockIcon,
  MergeIcon,
  OcrSearchIcon,
  OrganizeIcon,
  PageNumbersIcon,
  PagesIcon,
  PdfToWordIcon,
  ProductionSetIcon,
  ArrowLineIcon,
  CalloutIcon,
  PlugIcon,
  RedactIcon,
  RectangleIcon,
  RotateIcon,
  ScaleIcon,
  ScrubMetadataIcon,
  SensitiveScanIcon,
  ShieldCheckIcon,
  SignIcon,
  SlipSheetIcon,
  StrikethroughIcon,
  TableOfAuthoritiesIcon,
  TextBoxIcon,
  UnderlineIcon,
  WatermarkIcon,
  WrenchIcon,
} from "../icons";
import type { EditToolId } from "../lib/edits";
import { useBatesPrefix } from "../hooks/useBatesPrefix";
import type { TextEditState } from "../hooks/useTextEdit";
import { AccordionGroup } from "./AccordionGroup";
import { EditTextStatusPanel } from "./EditTextStatusPanel";
import { ErrorActions } from "./ErrorActions";
import { IconButton } from "./IconButton";
import { LoadingSun } from "./LoadingSun";
import { Switch } from "./Switch";
import { ToolRow } from "./ToolRow";
import "./ToolPanel.css";

type GroupId = "edit" | "annotate" | "organize" | "legal";
export type { EditDialogToolId, LegalToolId, OrganizeToolId };

const TOOL_PANEL_ICONS = {
  "prepare-for-filing": <BoltIcon variant="outline" size={16} />,
  "case-caption": <SlipSheetIcon size={16} />,
  "table-of-authorities": <TableOfAuthoritiesIcon size={16} />,
  "batch-cleanup": <BatchCleanupIcon size={16} />,
  "production-set": <ProductionSetIcon size={16} />,
  "combine-exhibits": <CombineExhibitsIcon size={16} />,
  sanitize: <ShieldCheckIcon size={16} />,
  redact: <RedactIcon size={16} />,
  "bates-numbering": <BatesIcon size={16} />,
  "scanner-2425": <SensitiveScanIcon size={16} />,
  "scrub-metadata": <ScrubMetadataIcon size={16} />,
  passwords: <LockIcon size={16} />,
  pages: <PagesIcon size={16} />,
  compress: <CompressIcon size={16} />,
  repair: <WrenchIcon size={16} />,
  "pdf-to-word": <PdfToWordIcon size={16} />,
  merge: <MergeIcon size={16} />,
  insert: <InsertIcon size={16} />,
  "insert-images": <InsertImageIcon size={16} />,
  crop: <CropIcon size={16} />,
  properties: <DocPropertiesIcon size={16} />,
  rotate: <RotateIcon size={16} />,
  textBox: <TextBoxIcon size={16} />,
  formText: <TextBoxIcon size={16} />,
  formCheckbox: <RectangleIcon size={16} />,
  callout: <CalloutIcon size={16} />,
  image: <ImageIcon size={16} />,
  highlight: <HighlightIcon size={16} />,
  underline: <UnderlineIcon size={16} />,
  strikethrough: <StrikethroughIcon size={16} />,
  draw: <DrawIcon size={16} />,
  shapeRect: <RectangleIcon size={16} />,
  shapeEllipse: <EllipseIcon size={16} />,
  shapeLine: <LineIcon size={16} />,
  shapeArrow: <ArrowLineIcon size={16} />,
  sign: <SignIcon size={16} />,
  stamp: <ExhibitStampIcon size={16} />,
  comment: <CommentIcon size={16} />,
  "edit-text": <EditIcon size={16} />,
  "page-numbers": <PageNumbersIcon size={16} />,
  watermark: <WatermarkIcon size={16} />,
} satisfies Record<
  | LegalToolId
  | OrganizeToolId
  | EditDialogToolId
  | (typeof TOOL_PANEL_EDIT_TOOLS)[number]["id"]
  | (typeof TOOL_PANEL_ANNOTATE_TOOLS)[number]["id"],
  ReactNode
>;

const MAKE_SEARCHABLE_TOOL = HELP_ONLY_TOOL_ENTRIES[0];
const EDIT_TEXT_TOOL = TOOL_PANEL_EDIT_TOOLS[0];

export type RedactionPhase = "idle" | "confirming" | "applying" | "verified" | "error";

export interface RedactionPanelState {
  phase: RedactionPhase;
  message: string | null;
  pendingCount: number;
  available: boolean;
  /** Correlation id of the recorded redaction failure, when this phase is an
   * actual failure rather than a capability gap. */
  diagnosticId?: string | null | undefined;
}

export interface BatesPanelState {
  applying: boolean;
  message: string | null;
}

export interface ScannerPanelState {
  scanning: boolean;
  message: string | null;
  hits: readonly SensitiveHit[];
  /**
   * True when the last scan could not read any text (image-only/near-empty
   * text layer) — the panel offers Make Searchable (OCR) instead of letting
   * a vacuous "no patterns found" read as a clean bill of health.
   */
  noReadableText?: boolean;
  /** Hit ids already sent to the redaction queue for the current scan. */
  markedHitIds?: readonly string[];
}

export interface ScrubMetadataPanelState {
  metadata: PdfMetadataSummary | null;
  scrubbing: boolean;
  message: string | null;
  removedFields: readonly string[];
}

// Shared status shape for every sidecar-engine action (Sanitize, Repair,
// Insert Images, Page Numbers, Watermark, Compress) -- one running/message
// pair since only one of these can ever be the visible expansion at a time.
export type SidecarStatus = {
  running: boolean;
  message: string | null;
  removed: readonly PdfSanitizeRemovedItem[];
  beforeBytes: number | null;
  afterBytes: number | null;
};

export interface ToolPanelProps {
  hasDocument: boolean;
  pageCount: number;
  ocrState: OcrUiState;
  ocrStarting: boolean;
  activeEditTool: EditToolId;
  activeTextEdit?: boolean;
  activeEditDialogTool: EditDialogToolId | null;
  activeLegalTool: string | null;
  activeOrganizeTool: string | null;
  onEditToolSelected: (toolId: EditToolId) => void;
  onTextEditSelected?: (() => void) | undefined;
  onEditDialogToolSelected: (toolId: EditDialogToolId) => void;
  onLegalToolSelected: (toolId: LegalToolId) => void;
  onOrganizeToolSelected: (toolId: OrganizeToolId) => void;
  onMakeSearchable: () => void;
  onForceOcr: () => void;
  redaction: RedactionPanelState;
  textEdit?: TextEditState | undefined;
  scanner: ScannerPanelState;
  pendingEdits: readonly PendingEdit[];
  onRemovePendingEdit: (id: string) => void;
  onRunScanner: () => void;
  onMarkScannerHit: (hit: SensitiveHit) => void;
  /** Batch counterpart of onMarkScannerHit: queues every unmarked hit. */
  onMarkAllScannerHits?: (() => void) | undefined;
  onHelpRequested: (articleId: string) => void;
  /**
   * Top-level entry point for "Connect to AI Agent" -- opens the same
   * settings surface as the File menu's "Open Raio to AI..." item. Not
   * routed through the ToolRow help-icon plumbing: this is a doorway to a
   * whole settings section, not a tool with its own help article.
   */
  onConnectToAi: () => void;
  onRotateLeft: () => void;
  onRotateRight: () => void;
  sidecarStatus: SidecarStatus;
  onApplyPageNumbers: (options: PdfPageNumbersOptions) => Promise<boolean>;
  onApplyWatermark: (options: PdfWatermarkOptions) => Promise<boolean>;
  compressAvailable: boolean;
  onCompress: (options: PdfCompressOptions) => Promise<boolean>;
  printMarkupAnnotations: boolean;
  onPrintMarkupAnnotationsChange: (next: boolean) => void;
  onFlattenMarkupAnnotations: () => void;
  markupAnnotationMessage: string | null;
  longProcessLockoutLabel?: string | null | undefined;
  experimentalFeaturesEnabled?: boolean;
  onExperimentalFeatureRequested?: (() => void) | undefined;
}

export function ToolPanel({
  hasDocument,
  pageCount,
  ocrState,
  ocrStarting,
  activeEditTool,
  activeTextEdit = false,
  activeEditDialogTool,
  activeLegalTool,
  activeOrganizeTool,
  onEditToolSelected,
  onTextEditSelected,
  onEditDialogToolSelected,
  onLegalToolSelected,
  onOrganizeToolSelected,
  onMakeSearchable,
  onForceOcr,
  redaction,
  textEdit,
  scanner,
  pendingEdits,
  onRemovePendingEdit,
  onRunScanner,
  onMarkScannerHit,
  onMarkAllScannerHits,
  onHelpRequested,
  onConnectToAi,
  onRotateLeft,
  onRotateRight,
  sidecarStatus,
  onApplyPageNumbers,
  onApplyWatermark,
  compressAvailable,
  onCompress,
  printMarkupAnnotations,
  onPrintMarkupAnnotationsChange,
  onFlattenMarkupAnnotations,
  markupAnnotationMessage,
  longProcessLockoutLabel = null,
  experimentalFeaturesEnabled = false,
  onExperimentalFeatureRequested,
}: ToolPanelProps) {
  const [openGroup, setOpenGroup] = useState<GroupId | null>("legal");
  const [collapsed, setCollapsedState] = useState(() => readUiPreferences().toolPanelCollapsed);
  function setCollapsed(next: boolean) {
    setCollapsedState(next);
    writeUiPreferences({ toolPanelCollapsed: next });
  }
  // A tool started from the menu bar or command bar still needs its
  // controls, so a newly active tool reopens the panel and its own group.
  function revealGroup(group: GroupId) {
    setCollapsed(false);
    setOpenGroup(group);
  }
  useEffect(() => {
    if (activeTextEdit || activeEditDialogTool) revealGroup("edit");
  }, [activeTextEdit, activeEditDialogTool]);
  useEffect(() => {
    if (activeOrganizeTool) revealGroup("organize");
  }, [activeOrganizeTool]);
  useEffect(() => {
    if (activeLegalTool) revealGroup("legal");
  }, [activeLegalTool]);
  const pendingComments = pendingEdits.filter(
    (edit): edit is Extract<PendingEdit, { kind: "comment" }> => edit.kind === "comment",
  );
  const pendingContentEdits = pendingEdits.filter((edit) => edit.kind !== "comment");
  const longProcessLocked = Boolean(longProcessLockoutLabel);

  function toggleGroup(group: GroupId) {
    setOpenGroup((current) => (current === group ? null : group));
  }

  return (
    <aside className={`tool-panel${collapsed ? " tool-panel--collapsed" : ""}`} aria-label="Tools">
      {collapsed ? (
        <button
          type="button"
          className="tool-panel__expand"
          aria-label="Show tools"
          title="Show tools"
          onClick={() => setCollapsed(false)}
        >
          <ChevronLeftIcon size={14} />
          <span>Tools</span>
        </button>
      ) : null}
      {/* Collapsing hides the tools rather than unmounting them, so a
          half-filled form (Bates prefix, page range) survives the round trip. */}
      <div className="tool-panel__content">
        <div className="tool-panel__header">
          <p className="tool-panel__heading">Tools</p>
          <button
            type="button"
            className="tool-panel__collapse"
            aria-label="Hide tools"
            title="Hide tools"
            onClick={() => setCollapsed(true)}
          >
            <ChevronRightIcon size={13} />
          </button>
        </div>
        {longProcessLockoutLabel ? (
          <p className="tool-panel__lockout-note" role="status">{longProcessLockoutLabel}</p>
        ) : null}

        <AccordionGroup
          id="edit"
          icon={<EditIcon size={16} />}
          label="Edit"
          isOpen={openGroup === "edit"}
          onToggle={() => toggleGroup("edit")}
        >
          <ToolRow
            icon={TOOL_PANEL_ICONS[EDIT_TEXT_TOOL.id]}
            label={EDIT_TEXT_TOOL.label}
            description={EDIT_TEXT_TOOL.description}
            selected={activeTextEdit}
            disabled={longProcessLocked}
            experimental
            locked={!experimentalFeaturesEnabled}
            onSelect={() => experimentalFeaturesEnabled ? onTextEditSelected?.() : onExperimentalFeatureRequested?.()}
          />
          {activeTextEdit && textEdit ? (
            <EditTextStatusPanel
              textEdit={textEdit}
              onHelp={() => onHelpRequested(EDIT_TEXT_TOOL.helpArticleId)}
            />
          ) : null}
          {EDIT_DIALOG_TOOLS.map((tool) => {
            const selected = activeEditDialogTool === tool.id;

            return (
              <div key={tool.id}>
                <ToolRow
                  icon={TOOL_PANEL_ICONS[tool.id]}
                  label={tool.label}
                  description={tool.description}
                  selected={selected}
                  onSelect={() => onEditDialogToolSelected(tool.id)}
                />
                {tool.id === "page-numbers" && selected ? (
                  <ToolExpansion onEscape={() => onEditDialogToolSelected("page-numbers")}>
                    <PageNumbersPanel
                      hasDocument={hasDocument}
                      pageCount={pageCount}
                      status={sidecarStatus}
                      onApply={onApplyPageNumbers}
                      onHelp={() => onHelpRequested(tool.helpArticleId)}
                    />
                  </ToolExpansion>
                ) : null}
                {tool.id === "watermark" && selected ? (
                  <ToolExpansion onEscape={() => onEditDialogToolSelected("watermark")}>
                    <WatermarkPanel
                      hasDocument={hasDocument}
                      pageCount={pageCount}
                      status={sidecarStatus}
                      onApply={onApplyWatermark}
                      onHelp={() => onHelpRequested(tool.helpArticleId)}
                    />
                  </ToolExpansion>
                ) : null}
              </div>
            );
          })}
        </AccordionGroup>

        <AccordionGroup
          id="annotate"
          icon={<HighlightIcon size={16} />}
          label="Annotate"
          isOpen={openGroup === "annotate"}
          onToggle={() => toggleGroup("annotate")}
        >
          {TOOL_PANEL_ANNOTATE_TOOLS.map((tool) => {
            const selected = activeEditTool === tool.id;

            return (
              <ToolRow
                key={tool.id}
                icon={TOOL_PANEL_ICONS[tool.id]}
                label={tool.label}
                description={tool.description}
                selected={selected}
                preserveTextSelection={isTextMarkupTool(tool.id)}
                onSelect={() => onEditToolSelected(tool.id)}
              />
            );
          })}
          <MarkupAnnotationControls
            hasDocument={hasDocument}
            printMarkupAnnotations={printMarkupAnnotations}
            onPrintMarkupAnnotationsChange={onPrintMarkupAnnotationsChange}
            onFlattenMarkupAnnotations={onFlattenMarkupAnnotations}
            message={markupAnnotationMessage}
          />
          {pendingContentEdits.length > 0 ? (
            <PendingEditsCard edits={pendingContentEdits} onRemove={onRemovePendingEdit} />
          ) : null}
          {pendingComments.length > 0 ? (
            <CommentsCard comments={pendingComments} onRemove={onRemovePendingEdit} />
          ) : null}
        </AccordionGroup>

        <AccordionGroup
          id="organize"
          icon={<OrganizeIcon size={16} />}
          label="Organize"
          isOpen={openGroup === "organize"}
          onToggle={() => toggleGroup("organize")}
        >
          {organizeToolsForPlatform(runtimePlatform()).map((tool) => {
            const selected = activeOrganizeTool === tool.id;

            return (
              <div key={tool.id}>
                <ToolRow
                  icon={TOOL_PANEL_ICONS[tool.id]}
                  label={tool.label}
                  description={tool.description}
                  selected={selected}
                  onSelect={() => onOrganizeToolSelected(tool.id)}
                />
                {tool.id === "rotate" && selected ? (
                  <ToolExpansion onEscape={() => onOrganizeToolSelected("rotate")}>
                    <RotatePanel
                      hasDocument={hasDocument}
                      onRotateLeft={onRotateLeft}
                      onRotateRight={onRotateRight}
                      onHelp={() => onHelpRequested(tool.helpArticleId)}
                    />
                  </ToolExpansion>
                ) : null}
                {tool.id === "compress" && selected ? (
                  <ToolExpansion onEscape={() => onOrganizeToolSelected("compress")}>
                    <CompressPanel
                      hasDocument={hasDocument}
                      available={compressAvailable}
                      status={sidecarStatus}
                      onCompress={onCompress}
                      onHelp={() => onHelpRequested(tool.helpArticleId)}
                    />
                  </ToolExpansion>
                ) : null}
              </div>
            );
          })}
        </AccordionGroup>

        <div className="tool-panel__top-row">
          <ToolRow
            icon={<OcrSearchIcon size={16} />}
            label={MAKE_SEARCHABLE_TOOL.label}
            description={MAKE_SEARCHABLE_TOOL.description}
            disabled={!hasDocument || longProcessLocked || isOcrActive(ocrState.phase, ocrStarting)}
            onSelect={onMakeSearchable}
          />
          <ToolRow
            icon={<OcrSearchIcon size={16} />}
            label="Redo searchable text"
            description="Rebuild the invisible searchable text by re-rendering the whole file."
            disabled={!hasDocument || longProcessLocked || isOcrActive(ocrState.phase, ocrStarting)}
            onSelect={onForceOcr}
          />
          {ocrState.phase === "done" ? (
            <OcrResultNotice ocrState={ocrState} />
          ) : null}
        </div>

        <ConnectToAiRow onSelect={onConnectToAi} />

        <AccordionGroup
          id="legal"
          icon={<ScaleIcon size={16} />}
          label="Legal"
          variant="legal"
          isOpen={openGroup === "legal"}
          onToggle={() => toggleGroup("legal")}
        >
          {LEGAL_TOOLS.map((tool) => {
            const selected = activeLegalTool === tool.id;

            return (
              <div key={tool.id}>
                <ToolRow
                  icon={TOOL_PANEL_ICONS[tool.id]}
                  label={tool.label}
                  description={tool.description}
                  selected={selected}
                  disabled={
                    longProcessLocked &&
                    (tool.id === "prepare-for-filing" || tool.id === "combine-exhibits")
                  }
                  experimental={"maturity" in tool && tool.maturity === "experimental"}
                  locked={"maturity" in tool && tool.maturity === "experimental" && !experimentalFeaturesEnabled}
                  onSelect={() => "maturity" in tool && tool.maturity === "experimental" && !experimentalFeaturesEnabled ? onExperimentalFeatureRequested?.() : onLegalToolSelected(tool.id)}
                />
                {tool.id === "redact" && selected ? (
                  <RedactionStatusPanel
                    state={redaction}
                    hasDocument={hasDocument}
                  />
                ) : null}
                {tool.id === "bates-numbering" && selected ? (
                  <InlineMessage tone="neutral" message="Configure Bates numbering in the document dialog." />
                ) : null}
                {tool.id === "scanner-2425" && selected ? (
                  <ScannerPanel
                    state={scanner}
                    hasDocument={hasDocument}
                    ocrBusy={isOcrActive(ocrState.phase, ocrStarting)}
                    onRunScanner={onRunScanner}
                    onMarkHit={onMarkScannerHit}
                    onMarkAllHits={onMarkAllScannerHits}
                    onMakeSearchable={onMakeSearchable}
                    onHelp={() => onHelpRequested(tool.helpArticleId)}
                  />
                ) : null}
                {tool.id === "scrub-metadata" && selected ? (
                  <InlineMessage tone="neutral" message="Inspect and scrub metadata in the document dialog." />
                ) : null}
                {tool.id === "passwords" && selected ? (
                  <InlineMessage tone="neutral" message="PDF Security opens over the document." />
                ) : null}
              </div>
            );
          })}
        </AccordionGroup>
      </div>
    </aside>
  );
}

// Top-level entry point (item 11) -- previously the only way to reach this
// surface was the Built-by-Macrify byline or the invisible native File menu.
// Copy follows the two-halves framing: no AI runs inside RaioPDF; this wires
// Raio up to the user's OWN AI tools. Deliberately calm, not a promo card --
// no badge, no accent wash, just a labeled row like everything else here.
function ConnectToAiRow({ onSelect }: { onSelect: () => void }) {
  return (
    <div className="tool-panel__ai-connect">
      <button type="button" className="tool-panel__ai-connect-button" onClick={onSelect}>
        <span className="tool-panel__ai-connect-icon">
          <PlugIcon size={16} />
        </span>
        <span className="tool-panel__ai-connect-copy">
          <span className="tool-panel__ai-connect-label">Connect to AI Agent</span>
          <span className="tool-panel__ai-connect-description">
            Let your own AI assistant drive Raio — nothing runs in the app itself.
          </span>
        </span>
      </button>
    </div>
  );
}

function MarkupAnnotationControls({
  hasDocument,
  printMarkupAnnotations,
  onPrintMarkupAnnotationsChange,
  onFlattenMarkupAnnotations,
  message,
}: {
  hasDocument: boolean;
  printMarkupAnnotations: boolean;
  onPrintMarkupAnnotationsChange: (next: boolean) => void;
  onFlattenMarkupAnnotations: () => void;
  message: string | null;
}) {
  const labelId = "markup-print-label";
  const descriptionId = "markup-print-description";

  return (
    <div className="tool-panel__inline-card" aria-label="Markup annotation options">
      <div className="tool-panel__switch-row">
        <div>
          <p id={labelId} className="tool-panel__card-title">Print markup</p>
          <p id={descriptionId} className="tool-panel__note">Saved annotations print by default.</p>
        </div>
        <Switch
          checked={printMarkupAnnotations}
          disabled={!hasDocument}
          onChange={onPrintMarkupAnnotationsChange}
          aria-labelledby={labelId}
          aria-describedby={descriptionId}
        />
      </div>
      <div className="tool-panel__button-row">
        <button
          type="button"
          className="tool-panel__secondary-button"
          disabled={!hasDocument}
          aria-label="Make markup permanent"
          onClick={onFlattenMarkupAnnotations}
        >
          Make markup permanent
        </button>
      </div>
      {message ? (
        <p className="tool-panel__status-line" role="status">{message}</p>
      ) : null}
    </div>
  );
}

interface OcrResultNoticeProps {
  ocrState: OcrUiState;
}

// The active phases (confirm/starting-engine/processing/verifying) live in
// the OcrDialog now -- this only ever renders for the terminal done/error
// phases, as a brief result line under the Make Searchable/Force re-OCR
// buttons, reusing the same InlineMessage pattern every other tool in this
// panel (Redact, Sanitize, Repair, Compress, Scrub Metadata)
// already uses for its own result/availability messaging.
function OcrResultNotice({ ocrState }: OcrResultNoticeProps) {
  const message = ocrState.message ?? "OCR finished.";

  // A "done" result that finished with imperfect pages carries a "caution"
  // tone (light amber) instead of the green success tone -- the searchable
  // copy was still produced, but the notice reads as a heads-up, not a win.
  const doneTone = ocrState.tone === "caution" ? "caution" : "ok";

  return (
    <InlineMessage tone={doneTone} message={message} />
  );
}

function RedactionStatusPanel({
  state,
  hasDocument,
}: {
  state: RedactionPanelState;
  hasDocument: boolean;
}) {
  if (!hasDocument) {
    return <InlineMessage tone="neutral" message="Open a PDF before marking redactions." />;
  }

  if (!state.available) {
    return <InlineMessage tone="neutral" message="This tool only works in the installed RaioPDF app." />;
  }

  if (state.phase === "confirming") {
    return null;
  }

  if (state.message) {
    return (
      <>
        <InlineMessage
          tone={state.phase === "error" ? "danger" : state.phase === "verified" ? "ok" : "neutral"}
          message={state.message}
        />
        {state.phase === "error" ? (
          <ErrorActions className="tool-panel__report" diagnosticId={state.diagnosticId} compact />
        ) : null}
      </>
    );
  }

  return (
    <InlineMessage
      tone="neutral"
      message="Drag boxes on the page, or use Search text in the canvas mode bar."
    />
  );
}

export function BatesPanel({
  state,
  hasDocument,
  pageCount,
  onApply,
}: {
  state: BatesPanelState;
  hasDocument: boolean;
  pageCount: number;
  onApply: (options: PdfBatesStampOptions) => Promise<boolean>;
}) {
  const {
    prefix,
    setPrefix,
    noPrefix,
    setNoPrefix,
    effectivePrefix,
    prefixMissing,
    gateMessage,
  } = useBatesPrefix();
  const [start, setStart] = useState(1);
  const [digits, setDigits] = useState(6);
  const [placement, setPlacement] = useState<PdfStampPlacement>({
    edge: "footer",
    align: "right",
  });
  const [localMessage, setLocalMessage] = useState<string | null>(null);
  const preview = useMemo(
    () => `${effectivePrefix}${String(Math.max(0, start)).padStart(Math.max(1, digits), "0")}`,
    [digits, effectivePrefix, start],
  );
  const lastNumber = start + Math.max(0, pageCount - 1);
  const overflows = Number.isFinite(lastNumber) && lastNumber >= 10 ** digits;
  const message = localMessage ?? state.message;

  async function apply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setLocalMessage(null);

    if (!hasDocument) {
      setLocalMessage("Open a PDF before applying Bates numbers.");
      return;
    }

    if (prefixMissing) {
      setLocalMessage(gateMessage);
      return;
    }

    if (overflows) {
      setLocalMessage("Increase digits or lower the start number so every page fits.");
      return;
    }

    const applied = await onApply({
      prefix: effectivePrefix,
      start,
      digits,
      placement,
      fontSizePt: 10,
    });

    if (!applied) {
      setLocalMessage("Bates numbers could not be applied. Check the format and try again.");
    }
  }

  return (
    <form className="tool-panel__inline-card" onSubmit={apply}>
      <div className="tool-panel__field">
        <label htmlFor="bates-prefix">Prefix</label>
        <input
          id="bates-prefix"
          value={prefix}
          placeholder="e.g. SMITH"
          disabled={noPrefix}
          onChange={(event) => setPrefix(event.target.value)}
        />
      </div>
      <label className="tool-panel__check-row" title="Stamp Bates numbers with no letter prefix — numbers only.">
        <input
          type="checkbox"
          checked={noPrefix}
          onChange={(event) => setNoPrefix(event.target.checked)}
        />
        No prefix (numbers only)
      </label>
      <div className="tool-panel__field-grid">
        <div className="tool-panel__field">
          <label htmlFor="bates-start">Start</label>
          <input
            id="bates-start"
            type="number"
            min="0"
            value={start}
            onChange={(event) => setStart(Number(event.target.value))}
          />
        </div>
        <div className="tool-panel__field">
          <label htmlFor="bates-digits">Digits</label>
          <input
            id="bates-digits"
            type="number"
            min="1"
            max="12"
            value={digits}
            onChange={(event) => setDigits(Number(event.target.value))}
          />
        </div>
      </div>
      <div className="tool-panel__field">
        <label htmlFor="bates-position">Position</label>
        <select
          id="bates-position"
          value={`${placement.edge}-${placement.align}`}
          onChange={(event) => setPlacement(parsePlacement(event.target.value))}
        >
          <option value="footer-left">Footer left</option>
          <option value="footer-center">Footer center</option>
          <option value="footer-right">Footer right</option>
          <option value="header-left">Header left</option>
          <option value="header-center">Header center</option>
          <option value="header-right">Header right</option>
        </select>
      </div>
      <span className="tool-panel__preview-chip" aria-label="Bates preview">{preview}</span>
      {overflows ? (
        <p className="tool-panel__field-error">
          The last page would exceed the configured digit width.
        </p>
      ) : null}
      {message ? <p className="tool-panel__status-line">{message}</p> : null}
      <p className="tool-panel__note">Numbers are stamped into page content, not annotations.</p>
      <button
        type="submit"
        className="tool-panel__primary-button"
        disabled={!hasDocument || state.applying || overflows || prefixMissing}
        title={prefixMissing ? gateMessage : undefined}
      >
        Apply Bates Numbers
      </button>
    </form>
  );
}

function ScannerPanel({
  state,
  hasDocument,
  ocrBusy,
  onRunScanner,
  onMarkHit,
  onMarkAllHits,
  onMakeSearchable,
  onHelp,
}: {
  state: ScannerPanelState;
  hasDocument: boolean;
  ocrBusy: boolean;
  onRunScanner: () => void;
  onMarkHit: (hit: SensitiveHit) => void;
  onMarkAllHits?: (() => void) | undefined;
  onMakeSearchable: () => void;
  onHelp: () => void;
}) {
  const markedHitIds = new Set(state.markedHitIds ?? []);
  const unmarkedCount = state.hits.filter((hit) => !markedHitIds.has(hit.id)).length;

  return (
    <div className="tool-panel__inline-card">
      <div className="tool-panel__card-header">
        <p className="tool-panel__note">
          Assistive scan — not a substitute for review. Your jurisdiction&apos;s rules
          on sensitive information in filings govern (in Florida, Fla. R. Jud.
          Admin. 2.425).
        </p>
        <IconButton icon={<HelpIcon size={14} />} label="Help: Sensitive Info Scanner" onClick={onHelp} />
      </div>
      <button
        type="button"
        className="tool-panel__primary-button"
        disabled={!hasDocument || state.scanning}
        onClick={onRunScanner}
      >
        Scan Document
      </button>
      {/* `state.message` already carries the right copy for every outcome --
          "No obvious sensitive patterns found...", "N possible items found.",
          or a genuine failure like "The scanner could not read text from
          this PDF." A second hardcoded "no patterns found" line here used to
          render underneath *any* message once scanning finished, including
          a real failure -- telling the reader the scan came back clean right
          after saying it didn't run. Don't duplicate/contradict it. */}
      {state.message ? <p className="tool-panel__status-line">{state.message}</p> : null}
      {state.noReadableText && !state.scanning ? (
        <button
          type="button"
          className="tool-panel__secondary-button"
          disabled={ocrBusy}
          title={ocrBusy ? "OCR is already running." : "Rebuild the searchable text, then run the scan again."}
          onClick={onMakeSearchable}
        >
          Make Searchable (OCR)…
        </button>
      ) : null}
      {state.hits.length ? (
        <>
          <button
            type="button"
            className="tool-panel__secondary-button"
            disabled={unmarkedCount === 0 || !onMarkAllHits}
            title={
              unmarkedCount === 0
                ? "Every hit is already marked for redaction."
                : "Queue every remaining hit as a redaction area in one step."
            }
            onClick={onMarkAllHits}
          >
            Mark all ({unmarkedCount}) for redaction
          </button>
          <div className="tool-panel__hit-list" role="list">
            {state.hits.map((hit) => {
              const marked = markedHitIds.has(hit.id);

              return (
                <div key={hit.id} className="tool-panel__hit" role="listitem">
                  <div className="tool-panel__hit-head">
                    <span className="tool-panel__category-chip">{hit.category}</span>
                    {hit.confidence === "lower" ? (
                      <span className="tool-panel__confidence-chip">Lower confidence</span>
                    ) : null}
                    <span>Page {hit.pageIndex + 1}</span>
                  </div>
                  <p>{hit.excerpt}</p>
                  <button
                    type="button"
                    className="tool-panel__secondary-button"
                    disabled={marked}
                    title={marked ? "Already queued — review marked areas in Redact." : undefined}
                    onClick={() => onMarkHit(hit)}
                  >
                    {marked ? "Marked for redaction" : "Mark for redaction"}
                  </button>
                </div>
              );
            })}
          </div>
        </>
      ) : null}
    </div>
  );
}

export function ScrubMetadataPanel({
  state,
  hasDocument,
  onScrub,
}: {
  state: ScrubMetadataPanelState;
  hasDocument: boolean;
  onScrub: () => void;
}) {
  return (
    <div className="tool-panel__inline-card">
      {state.metadata ? (
        <table className="tool-panel__metadata-table">
          <tbody>
            {state.metadata.rows.map((row) => (
              <tr key={row.label}>
                <th scope="row">{row.label}</th>
                <td>{row.value}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <p className="tool-panel__status-line">Open a PDF to inspect metadata.</p>
      )}
      {state.removedFields.length ? (
        <p className="tool-panel__status-line" data-tone="ok">
          Removed {state.removedFields.join(", ")}.
        </p>
      ) : null}
      {state.message ? <p className="tool-panel__status-line">{state.message}</p> : null}
      <p className="tool-panel__note">Does not affect page content or annotations.</p>
      <button
        type="button"
        className="tool-panel__primary-button"
        disabled={!hasDocument || state.scrubbing}
        onClick={onScrub}
      >
        Scrub Metadata
      </button>
    </div>
  );
}

function PendingEditsCard({
  edits,
  onRemove,
}: {
  edits: readonly PendingEdit[];
  onRemove: (id: string) => void;
}) {
  return (
    <div className="tool-panel__inline-card">
      <p className="tool-panel__card-title">
        {edits.length} pending {edits.length === 1 ? "edit" : "edits"}
      </p>
      <p className="tool-panel__note">Applied to the document when you save.</p>
      <div className="tool-panel__pending-list" role="list">
        {edits.map((edit) => {
          const { label, detail } = describePendingEdit(edit);

          return (
            <div key={edit.id} className="tool-panel__pending-row" role="listitem">
              <span className="tool-panel__pending-text">
                <span className="tool-panel__pending-label">
                  {label} · Page {edit.pageIndex + 1}
                </span>
                {detail ? (
                  <span className="tool-panel__pending-detail">{detail}</span>
                ) : null}
              </span>
              <button
                type="button"
                className="tool-panel__pending-remove"
                aria-label={`Remove pending ${label.toLowerCase()} on page ${edit.pageIndex + 1}`}
                onClick={() => onRemove(edit.id)}
              >
                ×
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function CommentsCard({
  comments,
  onRemove,
}: {
  comments: ReadonlyArray<Extract<PendingEdit, { kind: "comment" }>>;
  onRemove: (id: string) => void;
}) {
  return (
    <div className="tool-panel__inline-card">
      <p className="tool-panel__card-title">
        {comments.length} {comments.length === 1 ? "comment" : "comments"}
      </p>
      <p className="tool-panel__note">Saved as real PDF annotations, not baked content.</p>
      <div className="tool-panel__pending-list" role="list">
        {comments.map((comment) => (
          <div key={comment.id} className="tool-panel__pending-row" role="listitem">
            <span className="tool-panel__pending-text">
              <span className="tool-panel__pending-label">Page {comment.pageIndex + 1}</span>
              <span className="tool-panel__pending-detail">{excerpt(comment.text)}</span>
            </span>
            <button
              type="button"
              className="tool-panel__pending-remove"
              aria-label={`Delete comment on page ${comment.pageIndex + 1}`}
              onClick={() => onRemove(comment.id)}
            >
              ×
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}


export function InlineMessage({
  tone,
  message,
}: {
  tone: "neutral" | "ok" | "danger" | "caution";
  message: string;
}) {
  return (
    <div className="tool-panel__inline-card" data-tone={tone} role="status">
      <p className="tool-panel__card-copy">{message}</p>
    </div>
  );
}

function parsePlacement(value: string): PdfStampPlacement {
  const [edge, align] = value.split("-");

  return {
    edge: edge === "header" ? "header" : "footer",
    align: align === "left" || align === "center" ? align : "right",
  };
}

function parsePlacementValue(value: string): PdfPageNumbersOptions["placement"] {
  const [edge, align] = value.split("-");

  return {
    edge: edge === "header" ? "header" : "footer",
    align: align === "left" || align === "right" ? align : "center",
  };
}

// Wraps an inline tool's expanded form. Mounted only while its ToolRow is
// selected, so entry gets the CSS keyframe below; there's no exit animation,
// matching every other appear-on-demand card in this panel (Redact confirm,
// Scanner results, etc.) -- collapse is an unmount, not a reverse transition.
// Escape while focus is anywhere inside re-fires the same select handler
// that opened the tool, which item 18's toggle-off-on-reselect logic in
// App.tsx turns into a close.
function ToolExpansion({
  onEscape,
  children,
}: {
  onEscape: () => void;
  children: ReactNode;
}) {
  return (
    <div
      className="tool-row__expansion"
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          onEscape();
        }
      }}
    >
      {children}
    </div>
  );
}

function RotatePanel({
  hasDocument,
  onRotateLeft,
  onRotateRight,
  onHelp,
}: {
  hasDocument: boolean;
  onRotateLeft: () => void;
  onRotateRight: () => void;
  onHelp: () => void;
}) {
  return (
    <div className="tool-panel__inline-card">
      <div className="tool-panel__card-header">
        <p className="tool-panel__card-title">Rotate Pages</p>
        <IconButton icon={<HelpIcon size={14} />} label="Help: Rotate Pages" onClick={onHelp} />
      </div>
      <div className="tool-panel__button-row">
        <button
          type="button"
          className="tool-panel__secondary-button"
          disabled={!hasDocument}
          onClick={onRotateLeft}
        >
          <RotateIcon size={15} className="tool-panel__icon-mirror" />
          Rotate Left
        </button>
        <button
          type="button"
          className="tool-panel__secondary-button"
          disabled={!hasDocument}
          onClick={onRotateRight}
        >
          <RotateIcon size={15} />
          Rotate Right
        </button>
      </div>
      <p className="tool-panel__note">Rotates the selected pages.</p>
    </div>
  );
}

function PageNumbersPanel({
  hasDocument,
  pageCount,
  status,
  onApply,
  onHelp,
}: {
  hasDocument: boolean;
  pageCount: number;
  status: SidecarStatus;
  onApply: (options: PdfPageNumbersOptions) => Promise<boolean>;
  onHelp: () => void;
}) {
  const [range, setRange] = useState(formatDefaultRange(pageCount));
  const [format, setFormat] = useState<PdfPageNumbersOptions["format"]>("number");
  const [startAt, setStartAt] = useState(1);
  const [fontSizePt, setFontSizePt] = useState(11);
  const [placement, setPlacement] = useState<PdfPageNumbersOptions["placement"]>({
    edge: "footer",
    align: "center",
  });
  const [touched, setTouched] = useState(false);
  const parsed = useMemo(() => parsePageRanges(range, pageCount), [pageCount, range]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setTouched(true);

    if (parsed.error) {
      return;
    }

    await onApply({
      startAt,
      pageIndexes: parsed.pageIndexes,
      format,
      placement,
      fontSizePt,
    });
  }

  return (
    <form className="tool-panel__inline-card" onSubmit={submit}>
      <div className="tool-panel__card-header">
        <p className="tool-panel__card-title">Page Numbers</p>
        <IconButton icon={<HelpIcon size={14} />} label="Help: Page Numbers" onClick={onHelp} />
      </div>
      <div className="tool-panel__field">
        <label htmlFor="page-number-range">Pages</label>
        <input id="page-number-range" value={range} onBlur={() => setTouched(true)} onChange={(event) => setRange(event.target.value)} />
        {touched && parsed.error ? <span className="tool-panel__field-error">{parsed.error}</span> : null}
      </div>
      <div className="tool-panel__field-grid">
        <div className="tool-panel__field">
          <label htmlFor="page-number-start">Start at</label>
          <input id="page-number-start" type="number" min="0" value={startAt} onChange={(event) => setStartAt(Number(event.target.value))} />
        </div>
        <div className="tool-panel__field">
          <label htmlFor="page-number-size">Font size</label>
          <input id="page-number-size" type="number" min="1" value={fontSizePt} onChange={(event) => setFontSizePt(Number(event.target.value))} />
        </div>
      </div>
      <div className="tool-panel__field">
        <label htmlFor="page-number-format">Format</label>
        <select id="page-number-format" value={format} onChange={(event) => setFormat(event.target.value as PdfPageNumbersOptions["format"])}>
          <option value="number">1, 2, 3</option>
          <option value="page-of-total">Page N of M</option>
        </select>
      </div>
      <div className="tool-panel__field">
        <label htmlFor="page-number-position">Position</label>
        <select id="page-number-position" value={`${placement.edge}-${placement.align}`} onChange={(event) => setPlacement(parsePlacementValue(event.target.value))}>
          <option value="footer-left">Footer left</option>
          <option value="footer-center">Footer center</option>
          <option value="footer-right">Footer right</option>
          <option value="header-left">Header left</option>
          <option value="header-center">Header center</option>
          <option value="header-right">Header right</option>
        </select>
      </div>
      <SidecarStatusLine status={status} label="Applying page numbers" />
      <button type="submit" className="tool-panel__primary-button" disabled={!hasDocument || status.running}>
        Apply Page Numbers
      </button>
    </form>
  );
}

function WatermarkPanel({
  hasDocument,
  pageCount,
  status,
  onApply,
  onHelp,
}: {
  hasDocument: boolean;
  pageCount: number;
  status: SidecarStatus;
  onApply: (options: PdfWatermarkOptions) => Promise<boolean>;
  onHelp: () => void;
}) {
  const [text, setText] = useState("DRAFT");
  const [range, setRange] = useState(formatDefaultRange(pageCount));
  const [orientation, setOrientation] = useState<PdfWatermarkOptions["orientation"]>("diagonal");
  const [opacity, setOpacity] = useState(0.18);
  const [touched, setTouched] = useState(false);
  const parsed = useMemo(() => parsePageRanges(range, pageCount), [pageCount, range]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setTouched(true);

    if (parsed.error || !text.trim()) {
      return;
    }

    await onApply({
      text: text.trim(),
      pageIndexes: parsed.pageIndexes,
      orientation,
      opacity,
    });
  }

  return (
    <form className="tool-panel__inline-card" onSubmit={submit}>
      <div className="tool-panel__card-header">
        <p className="tool-panel__card-title">Watermark</p>
        <IconButton icon={<HelpIcon size={14} />} label="Help: Watermark" onClick={onHelp} />
      </div>
      <div className="tool-panel__button-row">
        <button type="button" className="tool-panel__secondary-button" onClick={() => setText("DRAFT")}>DRAFT</button>
        <button type="button" className="tool-panel__secondary-button" onClick={() => setText("CONFIDENTIAL")}>CONFIDENTIAL</button>
      </div>
      <div className="tool-panel__field">
        <label htmlFor="watermark-text">Text</label>
        <input id="watermark-text" value={text} onChange={(event) => setText(event.target.value)} />
      </div>
      <div className="tool-panel__field">
        <label htmlFor="watermark-range">Pages</label>
        <input id="watermark-range" value={range} onBlur={() => setTouched(true)} onChange={(event) => setRange(event.target.value)} />
        {touched && parsed.error ? <span className="tool-panel__field-error">{parsed.error}</span> : null}
      </div>
      <div className="tool-panel__field-grid">
        <div className="tool-panel__field">
          <label htmlFor="watermark-orientation">Direction</label>
          <select id="watermark-orientation" value={orientation} onChange={(event) => setOrientation(event.target.value as PdfWatermarkOptions["orientation"])}>
            <option value="diagonal">Diagonal</option>
            <option value="horizontal">Horizontal</option>
          </select>
        </div>
        <div className="tool-panel__field">
          <label htmlFor="watermark-opacity">Opacity</label>
          <input id="watermark-opacity" type="number" min="0.05" max="1" step="0.01" value={opacity} onChange={(event) => setOpacity(Number(event.target.value))} />
        </div>
      </div>
      <SidecarStatusLine status={status} label="Applying watermark" />
      <button type="submit" className="tool-panel__primary-button" disabled={!hasDocument || status.running}>
        Apply Watermark
      </button>
    </form>
  );
}

function CompressPanel({
  hasDocument,
  available,
  status,
  onCompress,
  onHelp,
}: {
  hasDocument: boolean;
  available: boolean;
  status: SidecarStatus;
  onCompress: (options: PdfCompressOptions) => Promise<boolean>;
  onHelp: () => void;
}) {
  const [quality, setQuality] = useState(5);
  const [grayscale, setGrayscale] = useState(false);

  return (
    <div className="tool-panel__inline-card">
      <div className="tool-panel__card-header">
        <p className="tool-panel__card-title">Compress</p>
        <IconButton icon={<HelpIcon size={14} />} label="Help: Compress" onClick={onHelp} />
      </div>
      {!available ? <DesktopCapabilityMessage /> : null}
      <div className="tool-panel__field">
        <label htmlFor="compress-quality">Quality</label>
        <input id="compress-quality" type="number" min="1" max="9" value={quality} onChange={(event) => setQuality(Number(event.target.value))} />
      </div>
      <label className="tool-panel__check-row">
        <input type="checkbox" checked={grayscale} onChange={(event) => setGrayscale(event.target.checked)} />
        Grayscale
      </label>
      {status.beforeBytes !== null && status.afterBytes !== null ? (
        <p className="tool-panel__status-line">
          {formatBytes(status.beforeBytes)} to {formatBytes(status.afterBytes)}
        </p>
      ) : null}
      <SidecarStatusLine status={status} label="Compressing PDF" />
      <button type="button" className="tool-panel__primary-button" disabled={!hasDocument || !available || status.running} onClick={() => void onCompress({ quality, grayscale })}>
        Compress PDF
      </button>
    </div>
  );
}

export function DesktopCapabilityMessage() {
  return (
    <p className="tool-panel__status-line">
      This tool only works in the installed RaioPDF app.
    </p>
  );
}

export function SidecarStatusLine({
  status,
  label,
}: {
  status: SidecarStatus;
  label: string;
}) {
  if (!status.message) {
    return null;
  }

  return (
    <p className="tool-panel__status-line tool-panel__status-line--inline">
      {status.running ? <LoadingSun size={13} label={label} /> : null}
      {status.message}
    </p>
  );
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) {
    return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

// Covers the confirm dialog too -- once "Make Searchable" is clicked, the
// buttons stay disabled through the confirm step and the whole run, not
// just while bytes are actually moving.
function isOcrActive(phase: OcrUiState["phase"], ocrStarting: boolean): boolean {
  return (
    ocrStarting ||
    phase === "confirm" ||
    phase === "starting-engine" ||
    phase === "processing" ||
    phase === "verifying"
  );
}
