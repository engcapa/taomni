import { workspaceDocumentSessions } from "../../lib/openFile/documentSessions";

interface EntryGroupsView {
  activeEditorGroupId: string;
  editorGroups: Record<string, { id: string; openOrder: readonly string[] }>;
}

/** Groups that currently show `entryKey`, in store order. */
export function groupsContainingEntry(ui: EntryGroupsView, entryKey: string): string[] {
  return Object.values(ui.editorGroups)
    .filter((group) => group.openOrder.includes(entryKey))
    .map((group) => group.id);
}

/**
 * Resolve the group a host request targets: the requesting group when it shows
 * the entry, then the active group, then any group that shows it.
 */
export function pickEntryGroup(ui: EntryGroupsView, entryKey: string, preferredGroupId?: string): string | undefined {
  const groups = groupsContainingEntry(ui, entryKey);
  if (preferredGroupId && groups.includes(preferredGroupId)) return preferredGroupId;
  if (groups.includes(ui.activeEditorGroupId)) return ui.activeEditorGroupId;
  return groups[0];
}

/**
 * Group holding the original (editing) view of a document, excluding the
 * caller's group. The first writable view attached to the document session owns
 * the edit lease; read-only copies and other groups are fallbacks.
 */
export function pickOwnerGroup(
  ui: EntryGroupsView,
  entryKey: string,
  docKey: string,
  excludeGroupId: string,
): string | undefined {
  const candidates = groupsContainingEntry(ui, entryKey).filter((id) => id !== excludeGroupId);
  if (candidates.length === 0) return undefined;
  const views = workspaceDocumentSessions.get(docKey)?.listViews() ?? [];
  const writer = views.find((view) => view.writable && candidates.includes(view.groupId));
  return writer?.groupId ?? candidates[0];
}
