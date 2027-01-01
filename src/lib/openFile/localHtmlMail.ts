/** Core invalidates the grants first. The event only asks this WebView to
 * reconcile its own references, including a detached tab awaiting reopen. */
import { useDocumentStore } from "../../stores/documentStore";
import { localHtmlMailIpc } from "../ipc/localHtmlMail";
import { type LocalHtmlOwner, orderedHtmlReferences } from "./localHtmlOwner";
import { resetLocalHtmlTabUiState } from "./localHtmlTransferState";
import { documentPathKey } from "./pathIdentity";
import { hasViewerHost } from "./viewerHosts";

export async function refreshMailPreviews(owner: LocalHtmlOwner, current: () => boolean): Promise<void> {
  const retired = await owner.refreshMail(current);
  if (!retired.length) return;
  const keep = new Set(orderedHtmlReferences(owner.getSnapshot()).map(doc => documentPathKey(doc.path)));
  for (const doc of retired) {
    resetLocalHtmlTabUiState(doc.id);
    const key = documentPathKey(doc.path);
    if (keep.has(key) || hasViewerHost(key)) continue;
    const store = useDocumentStore.getState();
    const file = store.documents[key];
    if (file?.readOnlyReason && !file.dirty && !file.saving) {
      store.release(doc.path, { temporaryOwner: "native" });
    }
  }
}

export function trackMailPreviews(owner: LocalHtmlOwner): () => void {
  let disposed = false;
  let stop: (() => void) | undefined;
  let running = false;
  let pending = false;
  const current = () => !disposed;
  const refresh = () => {
    if (disposed) return;
    if (running) {
      pending = true;
      return;
    }
    running = true;
    void refreshMailPreviews(owner, current).catch(() => {
      // A wakeup cannot override an unavailable, destroyed or locked owner.
      // A later authenticated refresh may retry on focus.
    }).finally(() => {
      running = false;
      if (pending) {
        pending = false;
        refresh();
      }
    });
  };
  window.addEventListener("focus", refresh);
  void localHtmlMailIpc.listen(refresh).then(unlisten => {
    if (disposed) unlisten();
    else {
      stop = unlisten;
      refresh();
    }
  }).catch(() => undefined);
  return () => {
    disposed = true;
    window.removeEventListener("focus", refresh);
    stop?.();
  };
}
