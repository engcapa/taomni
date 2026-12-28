import type { ViewerDocument } from "../lib/viewer";

// An exit or move can make the editor inert without changing the authority
// to persist its existing local draft. Symbol keys survive immutable updates,
// stay out of JSON and disappear with the document on final release.
const holders = Symbol("temporary-editor-holds");
type HeldDocument = ViewerDocument & { [holders]?: readonly symbol[] };

export function hasEditorHold(doc: ViewerDocument): boolean {
  return !!(doc as HeldDocument)[holders]?.length;
}

type Update = (change: (doc: HeldDocument) => HeldDocument) => void;

export function holdDocumentEdits(update: Update): () => void {
  const id = Symbol();
  update(doc => {
    if (doc.readOnlyReason || doc.large || doc.truncated || doc.loading || (doc.readOnly && !hasEditorHold(doc))) return doc;
    return { ...doc, [holders]: [...(doc[holders] ?? []), id], readOnly: true };
  });
  return () => update(doc => {
    if (!doc[holders]?.includes(id)) return doc;
    const remaining = doc[holders].filter(holder => holder !== id);
    if (remaining.length) return { ...doc, [holders]: remaining };
    const next = { ...doc, readOnly: !!doc.readOnlyReason || doc.large || doc.truncated };
    delete next[holders];
    return next;
  });
}
