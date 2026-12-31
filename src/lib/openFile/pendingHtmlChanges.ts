import { useSyncExternalStore } from "react";
import { PENDING_LOCAL_HTML_EVENT, PENDING_LOCAL_HTML_KEY, readPendingLocalHtml } from "./localHtmlRecovery";

export function subscribePendingHtml(listener: () => void): () => void {
  const changed = (event: StorageEvent) => {
    if (event.key === PENDING_LOCAL_HTML_KEY || event.key === null) listener();
  };
  window.addEventListener("storage", changed);
  window.addEventListener(PENDING_LOCAL_HTML_EVENT, listener);
  return () => {
    window.removeEventListener("storage", changed);
    window.removeEventListener(PENDING_LOCAL_HTML_EVENT, listener);
  };
}

export function pendingHtmlVersion(): string {
  try { return localStorage.getItem(PENDING_LOCAL_HTML_KEY) ?? ""; } catch { return ""; }
}

function hasPending(): boolean {
  return readPendingLocalHtml().length > 0;
}

/** The rail needs existence only. A storage event never triggers a file open. */
export function useHasPendingHtml(): boolean {
  return useSyncExternalStore(subscribePendingHtml, hasPending, () => false);
}
