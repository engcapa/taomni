// All embedded editors live on the main renderer. The native version
// endpoint also requires main to be the sole WebView. A pending editor,
// floating-window launch or mounted document always wins over a draft.
import { useLayoutEffect, useSyncExternalStore } from "react";

let active = 0;
let generation = 0;
let writing = false;
const changes = new Set<() => void>();

export function observeNotesOwnership(listener: () => void) {
  changes.add(listener);
  return () => { changes.delete(listener); };
}

function notify() {
  generation++;
  for (const listener of [...changes]) listener();
}

export function editorGeneration() {
  return active || writing ? null : generation;
}

/** Register the whole mount or the asynchronous opening of a floating window. */
export function enterNotesEditor() {
  if (writing) return null;
  active++;
  notify();
  let mounted = true;
  return () => {
    if (!mounted) return;
    mounted = false;
    active--;
    notify();
  };
}

export function useNotesCommitPending() {
  return useSyncExternalStore(observeNotesOwnership, () => writing, () => false);
}

export function useNotesEditorPending() {
  const pending = useNotesCommitPending();
  useLayoutEffect(() => {
    if (!pending) return enterNotesEditor() ?? undefined;
  }, [pending]);
  return pending;
}

/** Only an idle renderer can start a write. The user may reopen any
 * editor throughout inspection and preview. A brand new mount arriving
 * during the final SQLite command waits for readback or lease expiry. */
export function reserveNotesCommit(observed: number, expiresAtMs: number) {
  const left = expiresAtMs - Date.now();
  if (editorGeneration() !== observed || !Number.isSafeInteger(left) || left <= 0 || left > 60_000) return null;
  writing = true;
  notify();
  let held = true;
  const release = () => {
    if (!held) return;
    held = false;
    window.clearTimeout(timer);
    writing = false;
    notify();
  };
  // A lost IPC reply must not strand the ordinary editor. Once the
  // short-lived approval expires Core cannot start another write with it.
  const timer = window.setTimeout(release, left + 1_000);
  return { release, held: () => held };
}
