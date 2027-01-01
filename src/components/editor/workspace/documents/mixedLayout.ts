import type { EditorKind } from "../../../../lib/openFile/editorRouting";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import type { CodeWorkspaceFileRef } from "../../../../types";
import { fileKey } from "../model/paths";
import { validateLayoutTree, validateTreeGroupConsistency, type LayoutNode } from "../recursiveLayoutTree";
import {
  enqueuePendingLocalHtml, type PendingLocalHtmlRef, workspacePendingRef,
} from "../../../../lib/openFile/localHtmlRecovery";
import type { WorkspaceLayoutSnapshotV2 } from "../workspaceLayoutPersistence";

const kinds = new Set<EditorKind>(["code", "markdown", "notepad", "table", "module", "image", "html", "archive"]);
export const mixedLayoutKey = (id: string) => `taomni.codeWorkspace.layout.v3.${id}`;

interface LayoutEntry {
  ref: CodeWorkspaceFileRef;
  editor: EditorKind;
  explicitEditor?: EditorKind;
  readOnly?: boolean;
}
export type LayoutEntries = Record<string, LayoutEntry>;

export function layoutEntries(
  groups: WorkspaceLayoutSnapshotV2["editorGroups"],
  entries: Record<string, WorkspaceGroupEntry>,
): LayoutEntries {
  const result: LayoutEntries = {};
  for (const key of Object.values(groups).flatMap((group) => group.openOrder)) {
    const entry = entries[key];
    if (!entry || (entry.source && entry.source !== "local")) continue;
    // Offline previews require an explicit reopen. A layout cannot grant access.
    if (entry.editor === "html") continue;
    const { ref, editor, explicitEditor } = entry;
    result[key] = {
      ref: ref.kind === "root" ? { kind: "root", rootId: ref.rootId, path: ref.path }
        : { kind: "loose", id: ref.id, path: ref.path },
      editor,
      explicitEditor,
      readOnly: entry.readOnlyReason ? true : undefined,
    };
  }
  return result;
}

function decode(raw: string): WorkspaceLayoutSnapshotV2 {
  const { views, ...snapshot } = JSON.parse(raw);
  const { entries, layoutTreeV2, editorGroups, activeEditorGroupId } = snapshot;
  if (snapshot.version !== 3 || !entries || !views || !Object.hasOwn(editorGroups, activeEditorGroupId)
    || !validateLayoutTree(layoutTreeV2).valid
    || !validateTreeGroupConsistency(layoutTreeV2, editorGroups).consistent) throw Error("Invalid mixed layout");
  const keys = new Set(Object.values<WorkspaceLayoutSnapshotV2["editorGroups"][string]>(editorGroups)
    .flatMap((group) => group.openOrder));
  for (const [key, entry] of Object.entries<LayoutEntry>(entries)) {
    const { ref } = entry;
    if (!keys.has(key) || !kinds.has(entry.editor) || (entry.explicitEditor && entry.explicitEditor !== entry.editor)
      || !ref || !ref.path || typeof ref.path !== "string" || ref.path.includes("\0")
      || (ref.kind === "root" ? !ref.rootId || /(^|[\\/])\.\.([\\/]|$)|^[\\/]|^[a-z]:/i.test(ref.path)
        : ref.kind !== "loose" || !ref.id)
      || fileKey(ref) !== key) throw Error("Invalid editor reference");
  }
  return { ...snapshot, version: 2, viewStates: views };
}

export interface RemovedHtmlLayoutEntry {
  key: string;
  ref: CodeWorkspaceFileRef;
  readOnly: boolean;
}

export interface StrippedMixedLayout {
  snapshot: WorkspaceLayoutSnapshotV2;
  removed: RemovedHtmlLayoutEntry[];
}

function stripTreeHtml(node: LayoutNode, removedKeys: ReadonlySet<string>): LayoutNode {
  if (node.type === "leaf") {
    const openFileKeys = node.openFileKeys.filter((key) => !removedKeys.has(key));
    const activeKey = node.activeKey && removedKeys.has(node.activeKey)
      ? openFileKeys[0] ?? null
      : node.activeKey;
    return openFileKeys.length === node.openFileKeys.length && activeKey === node.activeKey
      ? node
      : { ...node, openFileKeys, activeKey };
  }
  const children = node.children.map((child) => stripTreeHtml(child, removedKeys));
  return children.every((child, index) => child === node.children[index]) ? node : { ...node, children };
}

/**
 * Remove retired HTML preview entries from a mixed layout snapshot. Returns the
 * cleaned snapshot (still valid under the v2/v3 validators) and the removed
 * entries so the caller can turn them into explicit pending references.
 */
export function stripHtmlLayoutEntries(snapshot: WorkspaceLayoutSnapshotV2): StrippedMixedLayout {
  const entries = snapshot.entries ?? {};
  const removed: RemovedHtmlLayoutEntry[] = [];
  for (const [key, entry] of Object.entries(entries)) {
    if (entry.editor === "html") {
      removed.push({ key, ref: entry.ref, readOnly: Boolean(entry.readOnly) });
    }
  }
  if (!removed.length) return { snapshot, removed };
  const removedKeys = new Set(removed.map((item) => item.key));
  const nextEntries: LayoutEntries = {};
  for (const [key, entry] of Object.entries(entries)) {
    if (!removedKeys.has(key)) nextEntries[key] = entry;
  }
  const editorGroups = Object.fromEntries(Object.entries(snapshot.editorGroups).map(([groupId, group]) => {
    const openOrder = group.openOrder.filter((key) => !removedKeys.has(key));
    const activeKey = group.activeKey && removedKeys.has(group.activeKey) ? openOrder[0] ?? null : group.activeKey;
    const previewKey = group.previewKey && removedKeys.has(group.previewKey) ? null : group.previewKey;
    const pinnedKeys = group.pinnedKeys.filter((key) => !removedKeys.has(key));
    return [groupId, { ...group, openOrder, activeKey, previewKey, pinnedKeys }];
  })) as WorkspaceLayoutSnapshotV2["editorGroups"];
  const viewStates = Object.fromEntries(Object.entries(snapshot.viewStates ?? {}).map(([groupId, views]) => {
    const kept = Object.fromEntries(Object.entries(views).filter(([key]) => !removedKeys.has(key)));
    return [groupId, kept];
  }));
  return {
    snapshot: {
      ...snapshot,
      entries: nextEntries,
      editorGroups,
      layoutTreeV2: stripTreeHtml(snapshot.layoutTreeV2, removedKeys),
      viewStates,
    },
    removed,
  };
}

export type LayoutPathResolver = (ref: CodeWorkspaceFileRef) => string | null;

interface LayoutSource {
  fallback?: string;
  snapshot: WorkspaceLayoutSnapshotV2;
}

function readSource(key: string, raw: string): LayoutSource | undefined {
  try { return { snapshot: decode(raw) }; } catch { /* Try the last good layout. */ }
  const fallback = localStorage.getItem(key + ".previous");
  if (!fallback) return;
  try { return { fallback, snapshot: decode(fallback) }; } catch { return; }
}

function preservePreviews(removed: RemovedHtmlLayoutEntry[], resolvePath?: LayoutPathResolver): void {
  const pending: PendingLocalHtmlRef[] = [];
  for (const { ref, readOnly } of removed) {
    const path = ref.kind === "loose" ? ref.path : resolvePath?.(ref);
    const item = path && workspacePendingRef(path, "workspace-layout", { readOnlyReason: readOnly ? "Read only" : undefined });
    if (!item) throw Error("Unresolved HTML preview in saved workspace");
    pending.push(item);
  }
  if (!enqueuePendingLocalHtml(pending)) throw Error("Pending HTML references could not be saved");
}

export function readMixedLayout(id: string, resolvePath?: LayoutPathResolver): WorkspaceLayoutSnapshotV2 | null {
  const key = mixedLayoutKey(id);
  const raw = localStorage.getItem(key);
  if (!raw) return null;
  const source = readSource(key, raw);
  if (!source) throw Error("No valid mixed layout");
  const { snapshot, removed } = stripHtmlLayoutEntries(source.snapshot);
  if (removed.length) {
    try {
      const data = encode(snapshot, snapshot.entries ?? {});
      preservePreviews(removed, resolvePath);
      publishLayout(key, data, raw, source);
    } catch {
      // Always return the sanitized layout. A later read or write retries
      // migration against the original source, including a valid fallback.
    }
  }
  return source.fallback ? { ...snapshot, layoutRecovered: true } : snapshot;
}

function encode(snapshot: WorkspaceLayoutSnapshotV2, entries: LayoutEntries) {
  const { viewStates, tabPolicyBackup: _backup, ...layout } = snapshot;
  const data = JSON.stringify({ ...layout, version: 3, entries, views: viewStates ?? {} });
  decode(data);
  return data;
}

export function writeMixedLayout(
  id: string,
  snapshot: WorkspaceLayoutSnapshotV2,
  entries: LayoutEntries | undefined,
  resolvePath?: LayoutPathResolver,
): void {
  const key = mixedLayoutKey(id);
  const raw = localStorage.getItem(key);
  const source = raw ? readSource(key, raw) : undefined;
  const current = source && stripHtmlLayoutEntries(source.snapshot);
  // Use one snapshot for inherited entries and the write guard. Reading via
  // readMixedLayout here would notify listeners before we capture the guard.
  const saved = entries ?? current?.snapshot.entries ?? {};
  const keys = new Set(Object.values(snapshot.editorGroups).flatMap((group) => group.openOrder));
  const data = encode(snapshot, Object.fromEntries(Object.entries(saved).filter(([key]) => keys.has(key))));
  if (raw === data) return;
  // Autosave must not overwrite the last retryable copy, even with explicit entries.
  if (current) preservePreviews(current.removed, resolvePath);
  publishLayout(key, data, raw, source);
}

function publishLayout(key: string, data: string, old: string | null, source?: LayoutSource): void {
  // Posting the pending-list event can switch profiles synchronously.
  if (localStorage.getItem(key) !== old
    || (source?.fallback !== undefined && localStorage.getItem(key + ".previous") !== source.fallback)) {
    throw Error("Mixed layout changed during recovery");
  }
  if (old) {
    localStorage.setItem(key + (source && !source.fallback ? ".previous" : ".corrupt"), old);
  }
  localStorage.setItem(key, data);
  if (localStorage.getItem(key) !== data) {
    if (old) localStorage.setItem(key, old);
    else localStorage.removeItem(key);
    throw Error("Mixed layout verification failed");
  }
}
