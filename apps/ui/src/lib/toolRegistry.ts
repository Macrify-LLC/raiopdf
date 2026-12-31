import type { EditToolId } from "./edits";
import type { RuntimePlatform } from "./runtimePlatform";

export type ToolGroupId = "edit" | "organize" | "comment-ocr" | "legal";

export interface ToolRegistryEntry {
  id: string;
  label: string;
  group: ToolGroupId;
  helpArticleId: string;
  tooltip?: string;
  description?: string;
  maturity?: "stable" | "experimental";
}

export const LEGAL_TOOLS = [
  { id: "prepare-for-filing", label: "Prepare for Filing", group: "legal", helpArticleId: "prepare-for-filing", description: "Check filing limits, normalize pages, split if needed, and verify the output." },
  { id: "case-caption", label: "Case Caption...", group: "legal", helpArticleId: "case-caption", description: "Fill a matter caption once, preview court caption styles, and save or prepend a caption page.", maturity: "experimental" },
  { id: "table-of-authorities", label: "Table of Authorities...", group: "legal", helpArticleId: "table-of-authorities", description: "Detect cited authorities, review them, and build a grouped, alphabetized table.", maturity: "experimental" },
  { id: "batch-cleanup", label: "Batch Cleanup", group: "legal", helpArticleId: "batch-cleanup", description: "Run OCR, cleanup, metadata removal, and filing splits across local PDFs." },
  { id: "production-set", label: "Production Set", group: "legal", helpArticleId: "production-set", description: "Build a Bates-numbered production package with index files and optional volumes." },
  { id: "combine-exhibits", label: "Combine with Exhibits", group: "legal", helpArticleId: "combine-exhibits", description: "Append exhibits, stamp exhibit labels, add bookmarks, and optionally add an index." },
  { id: "sanitize", label: "Sanitize...", group: "legal", helpArticleId: "sanitize", description: "Remove active content such as JavaScript, links, and embedded files." },
  { id: "redact", label: "Redact", group: "legal", helpArticleId: "redact", description: "Mark areas for permanent removal, then verify redacted content is gone." },
  { id: "bates-numbering", label: "Bates Numbering", group: "legal", helpArticleId: "bates-numbering", description: "Stamp page numbers into the PDF content with a prefix and fixed digit width." },
  { id: "scanner-2425", label: "Sensitive Info Scanner", group: "legal", helpArticleId: "scanner-2425", description: "Look for sensitive personal information -- Social Security, account, and license numbers." },
  { id: "scrub-metadata", label: "Scrub Metadata", group: "legal", helpArticleId: "scrub-metadata", description: "Inspect and remove document metadata without changing page content." },
  { id: "passwords", label: "PDF Security", group: "legal", helpArticleId: "passwords", description: "Review protection and create a separately verified, AES-256 protected copy." },
] as const satisfies readonly ToolRegistryEntry[];

export const ORGANIZE_TOOLS = [
  { id: "pages", label: "Organize Pages", group: "organize", helpArticleId: "pages", description: "Select, reorder, rotate, delete, extract, or split pages." },
  { id: "pdf-to-word", label: "PDF -> Word", group: "organize", helpArticleId: "pdf-to-word", description: "Convert one PDF to an editable Word document." },
  { id: "compress", label: "Compress...", group: "organize", helpArticleId: "compress", description: "Reduce a PDF's file size." },
  { id: "repair", label: "Repair...", group: "organize", helpArticleId: "repair", description: "Rebuild a PDF that won't open cleanly." },
  { id: "merge", label: "Merge PDFs...", group: "organize", helpArticleId: "merge", description: "Append other PDFs after the current document." },
  { id: "insert", label: "Insert from File...", group: "organize", helpArticleId: "insert", description: "Insert pages from another PDF at the selected position." },
  { id: "insert-images", label: "Insert images as pages...", group: "organize", helpArticleId: "insert-images", description: "Convert image files into PDF pages and insert them." },
  { id: "crop", label: "Crop / Resize...", group: "organize", helpArticleId: "crop", description: "Crop margins or resize selected pages to a standard page size." },
  { id: "properties", label: "Document Properties", group: "organize", helpArticleId: "properties", description: "View document metadata, size, page count, and text-layer status." },
  { id: "rotate", label: "Rotate Pages", group: "organize", helpArticleId: "rotate", description: "Rotate the selected pages clockwise." },
] as const satisfies readonly ToolRegistryEntry[];

/**
 * The Organize tools to list on a platform. PDF -> Word drives Microsoft Word,
 * which has no Linux version, so Linux leaves the row out instead of offering a
 * tool that can only fail.
 */
export function organizeToolsForPlatform(
  platform: RuntimePlatform,
): readonly (typeof ORGANIZE_TOOLS)[number][] {
  return platform === "linux"
    ? ORGANIZE_TOOLS.filter((tool) => tool.id !== "pdf-to-word")
    : ORGANIZE_TOOLS;
}

// Substantive document edits — operations that change the real PDF content
// (engine round-trips with review/commit), as opposed to the annotation
// overlays in TOOL_PANEL_ANNOTATE_TOOLS.
export const TOOL_PANEL_EDIT_TOOLS = [
  { id: "edit-text", label: "Edit Text", group: "edit", helpArticleId: "edit-text", description: "Find & replace across the document, or replace exactly the text you select — with a staged review.", maturity: "experimental" },
] as const satisfies readonly ToolRegistryEntry[];

// Annotation & markup overlays — pending edits layered over the page and
// applied on save. Comment leads the list because this group replaced the
// old standalone Comment section in the sidebar.
export const TOOL_PANEL_ANNOTATE_TOOLS = [
  { id: "comment", label: "Comment", group: "comment-ocr", helpArticleId: "comment", description: "Add a PDF note annotation on the current page." },
  { id: "textBox", label: "Text Box", group: "edit", helpArticleId: "textBox", description: "Place editable text on the current page before saving." },
  { id: "formText", label: "Create Fillable Text Field", group: "edit", helpArticleId: "form-authoring", description: "Add a reusable text field that remains fillable in ordinary PDF viewers." },
  { id: "formCheckbox", label: "Create Fillable Checkbox", group: "edit", helpArticleId: "form-authoring", description: "Add a reusable checkbox that remains fillable in ordinary PDF viewers." },
  { id: "callout", label: "Callout", group: "edit", helpArticleId: "callout", description: "Place a text box with a leader arrow pointing to a page spot." },
  { id: "image", label: "Image", group: "edit", helpArticleId: "image", description: "Place an image on the current page before saving." },
  { id: "highlight", label: "Highlight", group: "edit", helpArticleId: "highlight", description: "Drag over text to create a saved highlight mark." },
  { id: "underline", label: "Underline", group: "edit", helpArticleId: "underline", description: "Drag over text to create a saved underline mark." },
  { id: "strikethrough", label: "Strikethrough", group: "edit", helpArticleId: "strikethrough", description: "Drag over text to create a saved strikethrough mark." },
  { id: "draw", label: "Draw", group: "edit", helpArticleId: "draw", description: "Draw freehand ink that will be saved with the PDF." },
  { id: "shapeRect", label: "Rectangle", group: "edit", helpArticleId: "shapes", description: "Drag a rectangle that will be saved with the PDF." },
  { id: "shapeEllipse", label: "Ellipse", group: "edit", helpArticleId: "shapes", description: "Drag an ellipse that will be saved with the PDF." },
  { id: "shapeLine", label: "Line", group: "edit", helpArticleId: "shapes", description: "Drag a straight line that will be saved with the PDF." },
  { id: "shapeArrow", label: "Arrow", group: "edit", helpArticleId: "shapes", description: "Drag an arrow that will be saved with the PDF." },
  { id: "sign", label: "Sign", group: "edit", helpArticleId: "sign", description: "Place a signature image as a visible page edit." },
  { id: "stamp", label: "Exhibit Stamp", group: "edit", helpArticleId: "exhibit-stamp", description: "Stamp a numbered exhibit sticker whose number advances as you place it." },
] as const satisfies readonly (ToolRegistryEntry & { id: EditToolId })[];

export const EDIT_DIALOG_TOOLS = [
  { id: "page-numbers", label: "Page Numbers...", group: "edit", helpArticleId: "page-numbers", description: "Stamp generated page numbers into selected page positions." },
  { id: "watermark", label: "Watermark...", group: "edit", helpArticleId: "watermark", description: "Add repeated visible text across document pages." },
] as const satisfies readonly ToolRegistryEntry[];

export const COMMAND_BAR_EDIT_TOOLS = [
  { id: "select", label: "Select", group: "edit", helpArticleId: "getting-started", tooltip: "Select text or return to the normal pointer." },
  { id: "highlight", label: "Highlight", group: "edit", helpArticleId: "highlight", tooltip: "Drag over text to create a saved highlight mark." },
  { id: "underline", label: "Underline", group: "edit", helpArticleId: "underline", tooltip: "Drag over text to create a saved underline mark." },
  { id: "strikethrough", label: "Strikethrough", group: "edit", helpArticleId: "strikethrough", tooltip: "Drag over text to create a saved strikethrough mark." },
  { id: "textBox", label: "Text box", group: "edit", helpArticleId: "textBox", tooltip: "Place editable text on the current page before saving." },
  { id: "formText", label: "Fillable text", group: "edit", helpArticleId: "form-authoring", tooltip: "Create a reusable AcroForm text field." },
  { id: "formCheckbox", label: "Fillable checkbox", group: "edit", helpArticleId: "form-authoring", tooltip: "Create a reusable AcroForm checkbox." },
  { id: "callout", label: "Callout", group: "edit", helpArticleId: "callout", tooltip: "Place a text box with a leader arrow pointing to a page spot." },
  { id: "image", label: "Image", group: "edit", helpArticleId: "image", tooltip: "Place an image on the current page before saving." },
  { id: "comment", label: "Comment", group: "comment-ocr", helpArticleId: "comment", tooltip: "Add a PDF note annotation on the current page." },
  { id: "draw", label: "Draw", group: "edit", helpArticleId: "draw", tooltip: "Draw freehand ink that will be saved with the PDF." },
  { id: "shapeRect", label: "Rectangle", group: "edit", helpArticleId: "shapes", tooltip: "Drag a saved rectangle on the current page." },
  { id: "shapeEllipse", label: "Ellipse", group: "edit", helpArticleId: "shapes", tooltip: "Drag a saved ellipse on the current page." },
  { id: "shapeLine", label: "Line", group: "edit", helpArticleId: "shapes", tooltip: "Drag a saved line on the current page." },
  { id: "shapeArrow", label: "Arrow", group: "edit", helpArticleId: "shapes", tooltip: "Drag a saved arrow on the current page." },
  { id: "sign", label: "Sign", group: "edit", helpArticleId: "sign", tooltip: "Place a signature image as a visible page edit." },
  { id: "stamp", label: "Exhibit stamp", group: "edit", helpArticleId: "exhibit-stamp", tooltip: "Stamp a numbered exhibit sticker; the number advances as you place it." },
] as const satisfies readonly (ToolRegistryEntry & { id: EditToolId })[];

export const HELP_ONLY_TOOL_ENTRIES = [
  { id: "make-searchable", label: "Make Searchable (OCR)", group: "comment-ocr", helpArticleId: "make-searchable", description: "Make a scanned PDF searchable, and confirm the text came through." },
  { id: "import-word", label: "Import Word Document", group: "organize", helpArticleId: "import-word", description: "Convert a Word document to a PDF on your computer." },
] as const satisfies readonly ToolRegistryEntry[];

export const TOOL_REGISTRY = [
  ...LEGAL_TOOLS,
  ...ORGANIZE_TOOLS,
  ...TOOL_PANEL_EDIT_TOOLS,
  ...TOOL_PANEL_ANNOTATE_TOOLS,
  ...EDIT_DIALOG_TOOLS,
  ...COMMAND_BAR_EDIT_TOOLS,
  ...HELP_ONLY_TOOL_ENTRIES,
] as const satisfies readonly ToolRegistryEntry[];

export type LegalToolId = typeof LEGAL_TOOLS[number]["id"];
export type OrganizeToolId = typeof ORGANIZE_TOOLS[number]["id"];
export type EditDialogToolId = typeof EDIT_DIALOG_TOOLS[number]["id"];
