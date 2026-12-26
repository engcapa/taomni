import { useCallback, useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { BrowserTab } from "../../lib/ipc/browser";
import { runBrowserAction, useBrowserStore } from "../../stores/browserStore";
import { navigateFromAddress, stillOwnsAddress } from "./navigateFromAddress";
import { useBlankAddressClaim } from "./useBlankAddressClaim";

type Phase = "idle" | "pending" | "unconfirmed" | "not-started";

/** Keyboard editing remains local until this exact owner's navigation is acknowledged. */
export function useAddressSubmission(tab: BrowserTab, input: RefObject<HTMLInputElement | null>, finish: () => void) {
  const blank = useBlankAddressClaim(tab);
  const lease = useBrowserStore((state) => state.leaseId);
  const sequence = useRef(0);
  const pending = useRef<number | null>(null);
  const committing = useRef(false);
  const [phase, setPhase] = useState<Phase>("idle");
  const invalidate = useCallback(() => {
    ++sequence.current;
    pending.current = null;
    setPhase("idle");
  }, []);

  useLayoutEffect(() => {
    invalidate();
    return () => { ++sequence.current; pending.current = null; };
  }, [invalidate, tab.id, lease]);

  const submit = async (url: string, text: string) => {
    if (pending.current !== null) return;
    const before = useBrowserStore.getState();
    if (!stillOwnsAddress(before, tab.id)) { setPhase("unconfirmed"); return; }
    const seq = ++sequence.current;
    const active = () => seq === sequence.current && stillOwnsAddress(before, tab.id);
    pending.current = seq;
    setPhase("pending");
    if (before.addressDrafts[tab.id] !== text) before.setAddressDraft(tab.id, text);
    // The first edit of a placeholder is itself a Core revision mutation. Never
    // race Enter against it or replay the user's gesture into a later document.
    const claim = tab.kind === "web" && tab.phase === "blank" ? blank.begin() : undefined;
    const ready = claim === undefined || (claim !== null && await blank.confirm(claim, active));
    const outcome = ready && active() ? await navigateFromAddress(tab, url, active) : "unconfirmed";
    if (seq !== sequence.current) return;
    pending.current = null;
    if (!active()) { setPhase("idle"); return; }
    if (outcome !== "requested") { setPhase(outcome); return; }
    setPhase("idle");
    const now = useBrowserStore.getState();
    if (now.addressDrafts[tab.id] !== text) return;
    now.setAddressDraft(tab.id, null);
    const element = input.current;
    // An unfocused native renderer may still remember its last DOM input.
    // A late acknowledgement must not give keyboard focus to its page.
    const ownedFocus = !!element && !now.windowHidden && element.ownerDocument.hasFocus()
      && element.ownerDocument.activeElement === element;
    finish();
    if (!ownedFocus) return;
    committing.current = true;
    try { element.blur(); } finally { committing.current = false; }
    // A blur handler may have opened a dialog or changed tabs. The old gesture
    // never moves a newer owner's focus or dismisses an intentional selection.
    if (!active() || (element.ownerDocument.activeElement && element.ownerDocument.activeElement !== element.ownerDocument.body)) return;
    now.requestPageFocus();
    void runBrowserAction({ type: "focus", target: "page", tabId: tab.id });
  };
  return { phase, invalidate, submit, committing, claimOnEdit: blank.begin };
}
