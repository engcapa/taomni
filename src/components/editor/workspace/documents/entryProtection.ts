import type { CodeWorkspaceInstanceUi } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";

/** All eviction paths must consult the actual content owner, including Craft drafts. */
export function entryProtected(ui: CodeWorkspaceInstanceUi, key: string): boolean {
  const file = ui.openFiles[key];
  if (file?.dirty || file?.saving || file?.loading) return true;
  const entry = ui.workspaceEntries[key];
  if (!entry) return false;
  const { documents, moduleDrafts } = useDocumentStore.getState();
  const doc = documents[entry.docKey];
  const session = workspaceDocumentSessions.get(entry.docKey)?.getSnapshot();
  return Boolean(doc?.dirty || doc?.saving || doc?.loading || moduleDrafts[entry.docKey]
    || session?.dirty || session?.saving);
}
