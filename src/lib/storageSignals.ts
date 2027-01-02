import { isTauriRuntime } from "./runtime";

// No note IDs, account names, paths or credentials in these events.
const STATUS = "taomni:storage-activity";
export const STORAGE_CONFIGURATION = "taomni:storage-configuration";
export const MFA_COMMITTED = "taomni:mfa-committed";

export function storageActivity(wake: boolean) {
  if (wake) window.dispatchEvent(new Event(STORAGE_CONFIGURATION));
  window.dispatchEvent(new CustomEvent(STATUS, { detail: wake }));
}

export function watchStorage(onStatus: (wake: boolean) => void): () => void {
  const local = (event: Event) => onStatus((event as CustomEvent<boolean>).detail);
  window.addEventListener(STATUS, local);
  let closed = false;
  let release: (() => void) | undefined;
  if (isTauriRuntime()) {
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen("taomni://storage-status", () => { if (!closed) onStatus(false); })
    ).then((stop) => {
      if (closed) stop(); else release = stop;
    }).catch(() => {});
  }
  return () => {
    closed = true;
    release?.();
    window.removeEventListener(STATUS, local);
  };
}
