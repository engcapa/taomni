import type { EditorKind } from "../../../../lib/openFile/editorRouting";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import type { CodeWorkspaceFileRef } from "../../../../types";
import { fileKey } from "../model/paths";
import { validateLayoutTree, validateTreeGroupConsistency } from "../recursiveLayoutTree";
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

export function readMixedLayout(id: string): WorkspaceLayoutSnapshotV2 | null {
  const key = mixedLayoutKey(id);
  const raw = localStorage.getItem(key);
  if (!raw) return null;
  try {
    return decode(raw);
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
