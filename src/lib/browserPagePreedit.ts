import { invoke } from "@tauri-apps/api/core";
import { getAppPlatform } from "./runtime";

const owners = new WeakMap<HTMLTextAreaElement, object>();

// This capability lives only as long as its authenticated page stream. No
// input text, DOM handle, focus decision or script crosses the IPC boundary.
export function browserPagePreedit(windowInstance: string, ready: () => boolean) {
  if (getAppPlatform() !== "linux") return undefined;
  const owner = {};
  let current: HTMLTextAreaElement | null = null;
  return (field: HTMLTextAreaElement | null) => {
    if (field && (!ready() || field.ownerDocument !== document || document.activeElement !== field ||
        field.readOnly || field.disabled || !field.matches(".tb-frame > textarea[data-testid=bv2-page-input]"))) return;
    if (current === field) return;
    if (current && owners.get(current) === owner) {
      delete current.dataset.bv2Preedit;
      owners.delete(current);
    }
    current = field;
    if (field) {
      owners.set(field, owner);
      field.dataset.bv2Preedit = "active";
    }
    // Older Core versions have no preedit support. The signed renderer can
    // still handle WebKit's trusted commit-only input sequence in that case.
    void invoke("core_browser_page", { request: { intent: "syncPreedit", windowInstance } }).catch(() => {});
  };
}
