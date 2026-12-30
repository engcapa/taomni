import type { CodeWorkspaceFileRef } from "../../types";
import { classifyFile, isDelimitedFile, type FileKind } from "./classifyFile";
import { documentProvider } from "./documentProvider";
import type { PreviewOpenSuccess } from "./localHtml";

export type DocumentProviderInfo = NonNullable<ReturnType<typeof documentProvider>>;

export type EditorKind =
  | "code"
  | "notepad"
  | "markdown"
  | "module"
  | "table"
  | "image"
  | "html"
  | "archive";

export type Location =
  | { kind: "text"; line: number; column: number; endLine?: number; endColumn?: number }
  | { kind: "heading"; fragment: string }
  | { kind: "page"; page: number };

export type WorkspaceOpenOrigin =
  | "tree"
  | "new"
  | "picker"
  | "drop"
  | "goto"
  | "search"
  | "git"
  | "terminal"
  | "link"
  | "history"
  | "restore"
  | "module"
  | "initial";

export type WorkspaceSplitDirection = "left" | "right" | "up" | "down";

export interface WorkspaceOpenRequest {
  workspaceId: string;
  workspaceInstanceId: string;
  target: CodeWorkspaceFileRef | { kind: "absolute"; path: string };
  origin: WorkspaceOpenOrigin;
  editor?: EditorKind;
  groupId?: string;
  split?: WorkspaceSplitDirection;
  preview?: boolean;
  location?: Location;
  readOnlyReason?: string;
  source?: "local" | "remote-temp" | "mail-attachment";
  signal?: AbortSignal;
  /** After first display, a changed selection need not cancel an owned disk read. */
  isCurrent?: (phase?: "published") => boolean;
}

export type OpenOutcome =
  | { kind: "opened" | "reused"; docKey: string; viewId: string; groupId: string }
  | ({ kind: "html-preview"; docKey: string; recentPath?: string }
    & Pick<PreviewOpenSuccess, "ownerId" | "previewRef" | "disposition">)
  | { kind: "cancelled" | "stale" }
  | { kind: "failed"; code: string; detail: string; retryable: boolean };

export type EditorResolutionAction =
  | "open"
  | "open-code"
  | "open-notepad"
  | "open-system"
  | "reveal-explorer"
  | "install-module"
  | "enable-module"
  | "retry";

export interface EditorResolutionInput {
  path: string;
  explicitEditor?: EditorKind;
  sessionEditor?: EditorKind;
  hasDirtyTextDraft?: boolean;
  isProjectXml?: boolean;
  provider?: DocumentProviderInfo | null;
  providerAvailable?: boolean;
  providerUnavailableReason?: string;
  readOnlyReason?: string;
  fileKind?: FileKind;
}

export interface EditorResolution {
  editor: EditorKind;
  fileKind: FileKind;
  providerSlug?: string;
  providerUnavailableReason?: string;
  readOnlyReason?: string;
  unsupportedBinary?: boolean;
  canSwitchToCode: boolean;
  availableActions: EditorResolutionAction[];
  isProjectXml?: boolean;
}

export type WorkspaceDocumentOpener = (
  request: WorkspaceOpenRequest,
) => Promise<OpenOutcome>;

export interface WorkspaceAvailabilityCheck {
  exists: (workspaceId: string) => boolean;
}

const TEXT_READABLE_KINDS: ReadonlySet<FileKind> = new Set([
  "source",
  "text",
  "markdown",
  "html",
  "svg",
]);

export function isTextReadableKind(kind: FileKind): boolean {
  return TEXT_READABLE_KINDS.has(kind);
}

export function canSwitchEditorToCode(kind: FileKind, isProjectXml = false): boolean {
  return isTextReadableKind(kind) && !isProjectXml;
}

/**
 * Convert 0-based LSP coordinates ONCE into 1-based UTF-16 Location coordinates (§3.2).
 */
export function normalizeLocationFromLsp(
  position: { line: number; character: number },
  end?: { line: number; character: number },
): Extract<Location, { kind: "text" }> {
  const line = Math.max(1, Math.trunc(position.line) + 1);
  const column = Math.max(1, Math.trunc(position.character) + 1);
  if (!end) return { kind: "text", line, column };
  return {
    kind: "text",
    line,
    column,
    endLine: Math.max(line, Math.trunc(end.line) + 1),
    endColumn: Math.max(1, Math.trunc(end.character) + 1),
  };
}

/**
 * Clamp a 1-based UTF-16 Location into valid bounds of `text`.
 * Reports `clamped: true` when out-of-range coordinates were adjusted.
 */
export function clampTextLocation(
  location: Extract<Location, { kind: "text" }>,
  text: string,
): { location: Extract<Location, { kind: "text" }>; clamped: boolean } {
  const lines = text.split(/\r\n|\r|\n/);
  const maxLine = Math.max(1, lines.length);
  const rawLine = Math.trunc(location.line);
  const line = Math.min(Math.max(1, rawLine), maxLine);
  const lineLen = (lines[line - 1] ?? "").length;
  const maxCol = lineLen + 1;
  const rawCol = Math.trunc(location.column);
  const column = Math.min(Math.max(1, rawCol), maxCol);
  let clamped = line !== rawLine || column !== rawCol;

  if (location.endLine === undefined && location.endColumn === undefined) {
    return { location: { kind: "text", line, column }, clamped };
  }

  const rawEndLine = Math.trunc(location.endLine ?? line);
  const endLine = Math.min(Math.max(line, rawEndLine), maxLine);
  const endLineLen = (lines[endLine - 1] ?? "").length;
  const rawEndCol = Math.trunc(location.endColumn ?? column);
  const minEndCol = endLine === line ? column : 1;
  const endColumn = Math.min(Math.max(minEndCol, rawEndCol), endLineLen + 1);
  clamped = clamped || endLine !== rawEndLine || endColumn !== rawEndCol;

  return {
    location: { kind: "text", line, column, endLine, endColumn },
    clamped,
  };
}

function isExplicitEditorAllowed(
  requested: EditorKind,
  fileKind: FileKind,
  isProjectXml: boolean,
  hasProvider: boolean,
): boolean {
  if (requested === "code") return canSwitchEditorToCode(fileKind, isProjectXml);
  if (requested === "notepad") return isTextReadableKind(fileKind);
  if (requested === "markdown") return fileKind === "markdown";
  if (requested === "table") return fileKind === "text" || fileKind === "source";
  if (requested === "html") return fileKind === "html";
  if (requested === "image") return fileKind === "image" || fileKind === "svg";
  if (requested === "archive") return fileKind === "archive";
  if (requested === "module") return hasProvider || fileKind === "pdf" || fileKind === "document" || isProjectXml;
  return false;
}

/**
 * Pure file-to-editor resolver implementing §2.1 & §3.2 rules.
 *
 * Precedence:
 * 1. Explicit request editor (when safe/compatible for this file kind)
 * 2. Valid session-level editor override
 * 3. Dirty text draft preservation (e.g. dirty CSV/TSV stays in Notepad)
 * 4. Default classification + provider resolution
 */
export function resolveEditor(input: EditorResolutionInput): EditorResolution {
  const isProjectXml = !!input.isProjectXml;
  const rawKind = input.fileKind ?? classifyFile(input.path);
  const provider = input.provider !== undefined
    ? input.provider
    : documentProvider(input.path, isProjectXml, true);
  const fileKind: FileKind = isProjectXml || ((rawKind === "binary" || rawKind === "image") && provider)
    ? "document"
    : rawKind;
  const canSwitchToCode = canSwitchEditorToCode(rawKind, isProjectXml);
  const hasProvider = !!provider;

  const pickAllowed = (candidate: EditorKind | undefined): EditorKind | undefined => {
    if (!candidate) return undefined;
    if (isExplicitEditorAllowed(candidate, rawKind, isProjectXml, hasProvider)) {
      return candidate;
    }
    return undefined;
  };

  const chosenOverride = pickAllowed(input.explicitEditor) ?? pickAllowed(input.sessionEditor);

  if (chosenOverride) {
    const actions: EditorResolutionAction[] = ["open"];
    if (canSwitchToCode && chosenOverride !== "code") actions.push("open-code");
    if (isTextReadableKind(rawKind) && chosenOverride !== "notepad") actions.push("open-notepad");
    actions.push("open-system");
    return {
      editor: chosenOverride,
      fileKind,
      providerSlug: chosenOverride === "module" ? provider?.slug : undefined,
      providerUnavailableReason: chosenOverride === "module" && input.providerAvailable === false
        ? (input.providerUnavailableReason ?? "Module is not available")
        : undefined,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode,
      availableActions: actions,
      isProjectXml: isProjectXml || undefined,
    };
  }

  if (rawKind === "source") {
    return {
      editor: "code",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: true,
      availableActions: ["open", "open-notepad", "open-system"],
    };
  }

  if (rawKind === "markdown") {
    return {
      editor: "markdown",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: true,
      availableActions: ["open", "open-code", "open-notepad", "open-system"],
    };
  }

  if (isProjectXml || fileKind === "pdf" || fileKind === "document") {
    const unavailable = input.providerAvailable === false;
    const actions: EditorResolutionAction[] = unavailable
      ? ["install-module", "enable-module", "retry", "open-system"]
      : ["open", "open-system"];
    return {
      editor: "module",
      fileKind,
      providerSlug: provider?.slug,
      providerUnavailableReason: unavailable
        ? (input.providerUnavailableReason ?? "Required TaOffice module is disabled or not installed")
        : undefined,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: false,
      availableActions: actions,
      isProjectXml: isProjectXml || undefined,
    };
  }

  if (rawKind === "text") {
    if (isDelimitedFile(input.path)) {
      const editor: EditorKind = input.hasDirtyTextDraft ? "notepad" : "table";
      return {
        editor,
        fileKind: rawKind,
        readOnlyReason: input.readOnlyReason,
        canSwitchToCode: true,
        availableActions: editor === "table"
          ? ["open", "open-notepad", "open-code", "open-system"]
          : ["open", "open-code", "open-system"],
      };
    }
    return {
      editor: "notepad",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: true,
      availableActions: ["open", "open-code", "open-system"],
    };
  }

  if (rawKind === "html") {
    return {
      editor: "html",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: true,
      availableActions: ["open", "open-code", "open-notepad", "open-system"],
    };
  }

  if (rawKind === "svg") {
    return {
      editor: "image",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: true,
      availableActions: ["open", "open-code", "open-notepad", "open-system"],
    };
  }

  if (rawKind === "image") {
    return {
      editor: "image",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: false,
      availableActions: ["open", "open-system"],
    };
  }

  if (rawKind === "archive") {
    return {
      editor: "archive",
      fileKind: rawKind,
      readOnlyReason: input.readOnlyReason,
      canSwitchToCode: false,
      availableActions: ["open", "open-system"],
    };
  }

  // Unrecognized binary without a provider must NEVER route into a writable text editor.
  return {
    editor: "module",
    fileKind: "binary",
    unsupportedBinary: true,
    readOnlyReason: input.readOnlyReason ?? "Unsupported binary file",
    canSwitchToCode: false,
    availableActions: ["open-system", "reveal-explorer"],
  };
}

// ---------------------------------------------------------------------------
// Workspace document opener registry & per-group monotonic request sequences
// ---------------------------------------------------------------------------

const workspaceOpeners = new Map<string, WorkspaceDocumentOpener>();
const groupSequences = new Map<string, { latest: number }>();
// Clearing a workspace must never make an earlier in-flight open current
// again, even if the replacement uses the same instance and group IDs.
let nextOpenSequence = 0;
let workspaceAvailabilityCheck: WorkspaceAvailabilityCheck | null = null;
let fallbackWorkspaceOpener: WorkspaceDocumentOpener | null = null;

function groupSeqKey(workspaceInstanceId: string, groupId: string): string {
  return `${workspaceInstanceId}::${groupId}`;
}

export function nextGroupOpenSequence(workspaceInstanceId: string, groupId: string): number {
  const key = groupSeqKey(workspaceInstanceId, groupId);
  const next = ++nextOpenSequence;
  const scope = groupSequences.get(key);
  if (scope) scope.latest = next;
  else groupSequences.set(key, { latest: next });
  return next;
}

export function isGroupOpenSequenceCurrent(
  workspaceInstanceId: string,
  groupId: string,
  sequence: number,
): boolean {
  return groupSequences.get(groupSeqKey(workspaceInstanceId, groupId))?.latest === sequence;
}

/** Keep supersession distinct from closing and rebuilding the same workspace. */
export function captureGroupOpenScope(workspaceInstanceId: string, groupId: string): () => boolean {
  const key = groupSeqKey(workspaceInstanceId, groupId);
  const scope = groupSequences.get(key);
  return () => !!scope && groupSequences.get(key) === scope;
}

export function clearWorkspaceOpenSequences(workspaceInstanceId: string): void {
  const prefix = `${workspaceInstanceId}::`;
  for (const key of groupSequences.keys()) {
    if (key.startsWith(prefix)) groupSequences.delete(key);
  }
}

export function setWorkspaceAvailabilityCheck(check: WorkspaceAvailabilityCheck | null): void {
  workspaceAvailabilityCheck = check;
}

export function setFallbackWorkspaceOpener(opener: WorkspaceDocumentOpener | null): void {
  fallbackWorkspaceOpener = opener;
}

export function registerWorkspaceDocumentOpener(
  workspaceId: string,
  opener: WorkspaceDocumentOpener,
): () => void {
  workspaceOpeners.set(workspaceId, opener);
  return () => {
    if (workspaceOpeners.get(workspaceId) === opener) {
      workspaceOpeners.delete(workspaceId);
    }
  };
}

export function hasWorkspaceDocumentOpener(workspaceId: string): boolean {
  return workspaceOpeners.has(workspaceId);
}

/**
 * Dispatch a WorkspaceOpenRequest to the owning workspace's unified opener.
 * Rejects cleanly when the workspace has been closed or is unavailable instead
 * of silently stealing focus or opening an unrelated standalone window.
 */
export async function openWorkspaceDocument(
  request: WorkspaceOpenRequest,
): Promise<OpenOutcome> {
  if (request.signal?.aborted) {
    return { kind: "cancelled" };
  }
  const workspaceId = request.workspaceId.trim();
  if (!workspaceId) {
    return {
      kind: "failed",
      code: "workspace_unavailable",
      detail: "Workspace closed or unavailable",
      retryable: false,
    };
  }
  if (workspaceAvailabilityCheck && !workspaceAvailabilityCheck.exists(workspaceId)) {
    return {
      kind: "failed",
      code: "workspace_unavailable",
      detail: "Workspace closed or unavailable",
      retryable: false,
    };
  }
  const opener = workspaceOpeners.get(workspaceId) ?? fallbackWorkspaceOpener;
  if (!opener) {
    return {
      kind: "failed",
      code: "workspace_unavailable",
      detail: "Workspace closed or unavailable",
      retryable: false,
    };
  }
  return opener(request);
}
