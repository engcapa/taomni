import type { EditorKind } from "../../../../lib/openFile/editorRouting";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import type { CodeWorkspaceFileRef } from "../../../../types";
import { fileKey } from "../model/paths";
import { validateLayoutTree, validateTreeGroupConsistency, type LayoutNode } from "../recursiveLayoutTree";
import {
  commitWorkspacePendingLocalHtml, rollbackWorkspacePendingLocalHtml, stageWorkspacePendingLocalHtml,
  workspacePendingRef,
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
    // HTML entries are never written again: local HTML previews live in the
    // browser and old entries migrate to explicit pending references.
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
  const snapshot = JSON.parse(raw);
  const { entries, views, layoutTreeV2, editorGroups, activeEditorGroupId } = snapshot;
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

function persistStrippedLayout(id: string, snapshot: WorkspaceLayoutSnapshotV2): void {
  try {
    writeMixedLayout(id, snapshot, (snapshot.entries ?? {}) as LayoutEntries);
  } catch {
    // The original record stays for the next read; the in-memory snapshot is
    // already HTML-free so nothing auto-opens in this session.
  }
}

export function readMixedLayout(id: string, resolvePath?: LayoutPathResolver): WorkspaceLayoutSnapshotV2 | null {
  const key = mixedLayoutKey(id);
  const raw = localStorage.getItem(key);
  if (!raw) return null;
  try {
    const decoded = decode(raw);
    const stripped = stripHtmlLayoutEntries(decoded);
    if (!stripped.removed.length) return decoded;
    for (const entry of stripped.removed) {
      const path = resolvePath?.(entry.ref) ?? (entry.ref.kind === "loose" ? entry.ref.path : null);
      if (!path) continue;
      const pending = workspacePendingRef(path, "workspace-layout", { readOnlyReason: entry.readOnly ? "Read only" : undefined });
      if (pending) stageWorkspacePendingLocalHtml(pending);
    }
    if (commitWorkspacePendingLocalHtml()) persistStrippedLayout(id, stripped.snapshot);
    else rollbackWorkspacePendingLocalHtml();
    return stripped.snapshot;
  } catch (error) {
    const last = localStorage.getItem(key + ".previous");
    if (!last) throw error;
    return { ...decode(last), layoutRecovered: true };
  }
}

export function writeMixedLayout(id: string, snapshot: WorkspaceLayoutSnapshotV2, entries: LayoutEntries) {
  const key = mixedLayoutKey(id);
  const { viewStates, tabPolicyBackup: _backup, ...layout } = snapshot;
  const data = JSON.stringify({ ...layout, version: 3, entries, views: viewStates ?? {} });
  decode(data);
  const old = localStorage.getItem(key);
  if (old === data) return;
  if (old) {
    let valid = true;
    try { decode(old); } catch { valid = false; }
    localStorage.setItem(key + (valid ? ".previous" : ".corrupt"), old);
  }
  localStorage.setItem(key, data);
  if (localStorage.getItem(key) !== data) {
    if (old) localStorage.setItem(key, old);
    else localStorage.removeItem(key);
    throw Error("Mixed layout verification failed");
  }
}
