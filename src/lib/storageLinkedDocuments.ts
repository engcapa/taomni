import { isTauriRuntime } from "./runtime";

// Invalidate existing buffers only. No filesystem path travels in the event.
// The document store handles clean reloads and surfaces external changes to
// dirty editors without replacing their working copy.
export function observeLinkedDocuments(wake: () => void) {
  let closed = false;
  let release: (() => void) | undefined;
  let unsubscribe: (() => void) | undefined;
  if (isTauriRuntime()) {
    void Promise.all([import("@tauri-apps/api/event"), import("../stores/documentStore")]).then(async ([{ listen }, { useDocumentStore }]) => {
      if (closed) return;
      unsubscribe = useDocumentStore.subscribe((next, previous) => {
        if (next.documents === previous.documents) return;
        for (const [key, current] of Object.entries(next.documents)) {
          const prior = previous.documents[key];
          if (prior?.saving && !current.saving && current.savedHash !== prior.savedHash) {
            wake();
            break;
          }
        }
      });
      const stop = await listen("taomni://storage-linked", () => {
        if (closed) return;
        const { documents, checkExternal } = useDocumentStore.getState();
        for (const doc of Object.values(documents)) void checkExternal(doc.path).catch(() => {});
      });
      if (closed) stop();
      else release = stop;
    }).catch(() => {});
  }
  return () => { closed = true; release?.(); unsubscribe?.(); };
}
