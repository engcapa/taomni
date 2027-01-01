import type { ViewerDocument } from "../lib/viewer";
import { hasEditorHold } from "./documentEditHold";

export const VIEWER_DRAFTS_KEY = "taomni.viewer.drafts.v1";
export const MAX_LOCALSTORAGE_DRAFT_CHARS = 512 * 1024;
export type ViewerDraft = Pick<
  ViewerDocument,
  "path" | "content" | "savedContent" | "savedHash" | "encoding" | "bom" | "eol" | "savedEncoding" | "savedBom" | "savedEol" | "originalLineEndings"
> & { updatedAt?: number };

export function readViewerDrafts(): Record<string, ViewerDraft> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(VIEWER_DRAFTS_KEY) ?? "{}");
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    return Object.fromEntries(Object.entries(parsed).filter(([, value]) => {
      const draft = value as Partial<ViewerDraft> | null;
      return draft && typeof draft.path === "string" && typeof draft.content === "string"
        && typeof draft.savedHash === "string" && typeof draft.savedContent === "string"
        && typeof draft.encoding === "string" && ["LF", "CRLF", "CR", "mixed"].includes(draft.eol ?? "");
    }));
  } catch { return {}; }
}

/** Drop stale localStorage entries so a fresh native snapshot is not shadowed on restore. */
export function removeViewerDraftEntries(keys: Iterable<string>): void {
  try {
    const drafts = readViewerDrafts();
    let removed = false;
    for (const key of keys) {
      if (Object.prototype.hasOwnProperty.call(drafts, key)) {
        delete drafts[key];
        removed = true;
      }
    }
    if (removed) localStorage.setItem(VIEWER_DRAFTS_KEY, JSON.stringify(drafts));
  } catch {
    // Storage unavailable: the native snapshot still remains the freshest copy.
  }
}

function sameLineEndings(a: readonly string[] | undefined, b: readonly string[] | undefined): boolean {
  if (!Array.isArray(a) || !Array.isArray(b)) return a === b;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function sameViewerDraftContent(existing: ViewerDraft, next: Omit<ViewerDraft, "updatedAt">): boolean {
  return (
    existing.path === next.path
    && existing.content === next.content
    && existing.savedContent === next.savedContent
    && existing.savedHash === next.savedHash
    && existing.encoding === next.encoding
    && existing.bom === next.bom
    && existing.eol === next.eol
    && existing.savedEncoding === next.savedEncoding
    && existing.savedBom === next.savedBom
    && existing.savedEol === next.savedEol
    && sameLineEndings(existing.originalLineEndings, next.originalLineEndings)
  );
}

export function writeViewerDrafts(
  documents: Record<string, ViewerDocument>,
  options?: { force?: boolean },
): void {
  const drafts = readViewerDrafts();
  const now = Date.now();
  let changed = Boolean(options?.force);
  for (const [key, document] of Object.entries(documents)) {
    // Do not discard persisted drafts before an in-flight load (or failed read) applies readViewerDrafts().
    if (document.loading || document.error) continue;
    if (
      !document.dirty ||
      (document.readOnly && (!hasEditorHold(document) || !!document.readOnlyReason || document.large || document.truncated)) ||
      document.content.length > MAX_LOCALSTORAGE_DRAFT_CHARS ||
      document.savedContent.length > MAX_LOCALSTORAGE_DRAFT_CHARS
    ) {
      if (Object.prototype.hasOwnProperty.call(drafts, key)) {
        delete drafts[key];
        changed = true;
      }
      continue;
    }
    const next: Omit<ViewerDraft, "updatedAt"> = {
      path: document.path, content: document.content, savedContent: document.savedContent,
      savedHash: document.savedHash, encoding: document.encoding, bom: document.bom, eol: document.eol,
      savedEncoding: document.savedEncoding, savedBom: document.savedBom, savedEol: document.savedEol,
      originalLineEndings: document.originalLineEndings,
    };
    const existing = drafts[key];
    if (!options?.force && existing && sameViewerDraftContent(existing, next)) continue;
    drafts[key] = { ...next, updatedAt: now };
    changed = true;
  }
  if (changed) localStorage.setItem(VIEWER_DRAFTS_KEY, JSON.stringify(drafts));
}
