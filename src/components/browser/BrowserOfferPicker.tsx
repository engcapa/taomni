import { useEffect, useSyncExternalStore } from "react";
import { selectSaveFilePath } from "../../lib/ipc/files";
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../../lib/runtime";
import { useT } from "../../lib/i18n";
import { applyBrowserAction, useBrowserStore, type BrowserStoreState } from "../../stores/browserStore";

const handled = new Set<string>();
const watchers = new Set<() => void>();
let active: symbol | null = null;
let serial = 0;
const subscribe = (f: () => void) => { watchers.add(f); return () => { watchers.delete(f); }; };
const snapshot = () => serial;
const wake = () => { ++serial; watchers.forEach((f) => f()); };
const binding = (s: BrowserStoreState) => JSON.stringify([s.windowLabel, s.groupId, s.mountId, s.leaseId, s.epoch]);
export function forgetOfferPrompt(id?: string) { if (id) { handled.delete(id); wake(); } }
export function resetBrowserOfferPromptsForTests() { handled.clear(); active = null; wake(); }

/** One outstanding OS prompt in this shell, even across a React remount. A
 * late picker can never confirm a new lease. Ordinary downloads still need
 * only the system chooser; risk/overwrite are authoritative Core decisions. */
export function BrowserOfferPicker() {
  const offers = useBrowserStore((s) => s.snapshot?.offers);
  const decisions = useBrowserStore((s) => s.snapshot?.decisions);
  const key = useBrowserStore(binding);
  const version = useSyncExternalStore(subscribe, snapshot);
  const t = useT();
  useEffect(() => {
    for (const id of handled) if (!offers?.some((o) => o.offerId === id)) handled.delete(id);
    if (active || decisions?.length) return;
    const offer = offers?.find((o) => !handled.has(o.offerId));
    if (!offer) return;
    const token = Symbol();
    handled.add(offer.offerId); active = token;
    const owns = () => {
      const s = useBrowserStore.getState();
      return active === token && binding(s) === key && s.snapshot?.offers.some((o) => o.offerId === offer.offerId);
    };
    void (async () => {
      try {
        const title = offer.sourceOrigin ? t("browser.downloadSaveFrom", { origin: offer.sourceOrigin, type: offer.mime || t("browser.downloadUnknownType") }) : undefined;
        const state = useBrowserStore.getState();
        const previewPicker = () => owns() ? selectSaveFilePath(offer.suggestedName, undefined, title) : Promise.resolve(null);
        const path = isTauriRuntime()
          ? await invoke<string | null>("browser_download_pick_path", {
            offerId: offer.offerId, leaseId: state.leaseId, epoch: state.epoch,
            language: document.documentElement.lang?.toLowerCase().startsWith("zh") ? "zh" : "en",
          })
          : navigator.locks ? await navigator.locks.request("taomni-browser-save-picker", previewPicker) : await previewPicker();
        if (owns()) await applyBrowserAction({ type: "download.choose", offerId: offer.offerId, path: path ?? null });
      } catch {
        if (owns()) await applyBrowserAction({ type: "download.choose", offerId: offer.offerId, path: null }).catch(() => undefined);
      } finally {
        if (active === token) { active = null; if (binding(useBrowserStore.getState()) !== key) handled.delete(offer.offerId); wake(); }
      }
    })();
  }, [offers, decisions, key, version, t]);
  return null;
}
