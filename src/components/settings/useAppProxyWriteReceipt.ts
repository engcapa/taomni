import { useRef, useState } from "react";
import type { AppProxyConfig } from "../../lib/ipc";
import { isApplicationEditor } from "./appProxyChange";

type Status = { state: "saving" } | { state: "saved"; port?: number } | null;

/** Feedback is for the completed, owner-bound Core write, not the optimistic form.
 * Keep a separate generation from the save queue: beginning a new unsaved draft
 * must hide an earlier late receipt without cancelling a real, approved write. */
export function useAppProxyWriteReceipt() {
  const version = useRef(0);
  const [status, setStatus] = useState<Status>(null);
  function invalidate() {
    version.current++;
    setStatus(null);
  }
  function begin() {
    const ticket = ++version.current;
    setStatus({ state: "saving" });
    return ticket;
  }
  function finish(ticket: number | null, view?: AppProxyConfig) {
    if (ticket === null || ticket !== version.current) return;
    if (!isApplicationEditor(view)) {
      setStatus(null);
      return;
    }
    const actualPort = view.enabled && view.mode === "manual" && Number.isInteger(view.port)
      && view.port > 0 && view.port <= 65535 ? view.port : undefined;
    setStatus({ state: "saved", port: actualPort });
  }
  return { status, invalidate, begin, finish };
}
