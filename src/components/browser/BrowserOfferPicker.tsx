import { useEffect, useRef, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { browserSnapshot } from "../../lib/ipc/browser";
import { selectSaveFilePath } from "../../lib/ipc/files";
import { isTauriRuntime } from "../../lib/runtime";
import { useT } from "../../lib/i18n";
import { applyBrowserAction, useBrowserStore, type BrowserStoreState } from "../../stores/browserStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

const handled = new Set<string>();
const watchers = new Set<() => void>();
const presenters = new Set<symbol>();
type Failure = { owner: string; offer: string; stage: "open" | "choice" | "verify" };
let failure: Failure | null = null;
let active: symbol | null = null;
let serial = 0;
const subscribe = (f: () => void) => { watchers.add(f); return () => { watchers.delete(f); }; };
const snapshot = () => serial;
const wake = () => { ++serial; watchers.forEach((f) => f()); };
const binding = (s: BrowserStoreState) => JSON.stringify([s.windowLabel, s.groupId, s.mountId, s.leaseId, s.epoch]);
const ticket = (key: string, id: string) => JSON.stringify([key, id]);
const owns = (key: string, id: string) => {
  const s = useBrowserStore.getState();
  return s.status === "ready" && binding(s) === key && !!s.snapshot?.offers.some(o => o.offerId === id);
};
export function forgetOfferPrompt(id?: string) {
  if (!id) return;
  const owner = binding(useBrowserStore.getState());
  handled.delete(ticket(owner, id));
  if (failure?.owner === owner && failure.offer === id) failure = null;
  wake();
}
export function resetBrowserOfferPromptsForTests() { handled.clear(); active = null; failure = null; wake(); }

/** A native chooser error or an unacknowledged Core write is not an instruction
 * to cancel. A user-requested retry starts with authoritative current ownership,
 * never reuses an earlier path, and cannot answer an offer in another mount. */
async function recover(failed: Failure, choice: "retry" | "cancel") {
  if (active || failure !== failed || !owns(failed.owner, failed.offer)) return;
  const state = useBrowserStore.getState();
  if (!state.leaseId || state.snapshot?.decisions.length) return;
  const token = Symbol(); active = token; wake();
  const current = () => active === token && failure === failed && owns(failed.owner, failed.offer);
  try {
    const fresh = await browserSnapshot(state.leaseId, state.epoch);
    if (!current()) return;
    if (fresh.group.id !== state.groupId || fresh.group.windowLabel !== state.windowLabel ||
        fresh.revision < useBrowserStore.getState().revision || fresh.decisions.length) {
      failure = { ...failed, stage: "verify" }; return;
    }
    if (!fresh.offers.some(o => o.offerId === failed.offer)) { failure = null; return; }
    if (choice === "retry") {
      handled.delete(ticket(failed.owner, failed.offer)); failure = null; return;
    }
    const result = await applyBrowserAction({type:"download.choose", offerId:failed.offer, path:null});
    if (current()) failure = result.accepted ? null : { ...failed, stage: "verify" };
  } catch {
    if (current()) failure = { ...failed, stage:"verify" };
  } finally {
    if (active === token) { active = null; wake(); }
  }
}

export function BrowserOfferPicker() {
  const offers = useBrowserStore(s => s.snapshot?.offers);
  const decisions = useBrowserStore(s => s.snapshot?.decisions);
  const key = useBrowserStore(binding);
  const version = useSyncExternalStore(subscribe, snapshot);
  const t = useT();
  const presenter = useRef(Symbol());
  useEffect(() => {
    const self = presenter.current;
    presenters.add(self); wake();
    return () => { presenters.delete(self); wake(); };
  }, []);
  useEffect(() => {
    const live = new Set(offers?.map(o => ticket(key, o.offerId)));
    for (const id of handled) if (!live.has(id)) handled.delete(id);
    if (failure && !owns(failure.owner, failure.offer)) { failure = null; wake(); }
    if (active || failure || decisions?.length) return;
    const offer = offers?.find(o => !handled.has(ticket(key,o.offerId)));
    if (!offer || !owns(key,offer.offerId)) return;
    const token = Symbol();
    const id = offer.offerId;
    handled.add(ticket(key,id)); active = token;
    const current = () => active === token && owns(key,id);
    void (async () => {
      let stage: Failure["stage"] = "open";
      try {
        const title = offer.sourceOrigin ? t("browser.downloadSaveFrom", { origin: offer.sourceOrigin, type: offer.mime || t("browser.downloadUnknownType") }) : undefined;
        const state = useBrowserStore.getState();
        const previewPicker = () => current() ? selectSaveFilePath(offer.suggestedName, undefined, title) : Promise.resolve(null);
        const path = isTauriRuntime()
          ? await invoke<string | null>("browser_download_pick_path", {
            offerId:id, leaseId:state.leaseId, epoch:state.epoch,
            language:document.documentElement.lang?.toLowerCase().startsWith("zh") ? "zh" : "en",
          })
          : navigator.locks ? await navigator.locks.request("taomni-browser-save-picker",previewPicker) : await previewPicker();
        if (!current()) return;
        // Only the provider's explicit null is its no-selection result.
        if (path !== null && (typeof path !== "string" || path.length === 0)) {
          failure = {owner:key,offer:id,stage:"open"}; return;
        }
        stage = "choice";
        const result = await applyBrowserAction({type:"download.choose",offerId:id,path});
        if (!result.accepted && current()) failure = {owner:key,offer:id,stage};
      } catch {
        if (current()) failure = {owner:key,offer:id,stage};
      } finally {
        if (active === token) { active = null; wake(); }
      }
    })();
  }, [offers, decisions, key, version, t]);
  const f = failure;
  if (!f || f.owner !== key || !owns(key,f.offer) || decisions?.length ||
      presenters.values().next().value !== presenter.current) return null;
  const busy = active !== null;
  return <Modal title={t("browser.downloadPickerUnavailable")} testId="browser-save-pick-error" role="alertdialog"
    initialFocus='[data-testid="browser-save-pick-cancel"]' onCancel={() => { void recover(f,"cancel"); }}
    footer={<>
      <Button data-testid="browser-save-pick-retry" disabled={busy} onClick={() => void recover(f,"retry")}>{t("browser.downloadPickAgain")}</Button>
      <Button data-testid="browser-save-pick-cancel" disabled={busy} variant="primary" onClick={() => void recover(f,"cancel")}>{t("browser.downloadCancelOffer")}</Button>
    </>}>
    <p>{t(f.stage === "open" ? "browser.downloadPickerNotOpened" : f.stage === "choice" ? "browser.downloadChoiceUnconfirmed" : "browser.downloadOfferUnverified")}</p>
  </Modal>;
}
