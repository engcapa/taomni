import { useLayoutEffect, useRef } from "react";
import { nextBrowserRequestId, type BrowserTab } from "../../lib/ipc/browser";
import { runBrowserAction, useBrowserStore, type BrowserStoreState } from "../../stores/browserStore";
import { addressConflictRevision, stableAddressSource, stillOwnsAddress } from "./navigateFromAddress";

interface Claim {
  owner: BrowserStoreState;
  tab: BrowserTab;
  revision: Promise<number | null>;
}

function ownsBlank(owner: BrowserStoreState, tab: BrowserTab): boolean {
  if (tab.phase !== "blank" || !stillOwnsAddress(owner, tab.id)) return false;
  return stableAddressSource(tab, useBrowserStore.getState().snapshot?.group.tabs.find((item) => item.id === tab.id));
}

async function claimRevision(owner: BrowserStoreState, tab: BrowserTab, current: () => boolean): Promise<number | null> {
  const action = { type: "tab.claim", tabId: tab.id } as const;
  const requestId = nextBrowserRequestId("tab.claim");
  let result = await runBrowserAction(action, { requestId, baseRevision: owner.revision });
  const revision = addressConflictRevision(tab, owner, result, current);
  if (revision !== undefined) result = await runBrowserAction(action, { requestId, baseRevision: revision });
  return result?.accepted ? result.revision : null;
}

/** A Core-created blank can be removed on restore unless the first edit claims
 * it. Coalesce edits only within that exact mount, lease and blank document. */
export function useBlankAddressClaim(tab: BrowserTab) {
  const lease = useBrowserStore((state) => state.leaseId);
  const saved = useRef<Claim | null>(null);
  const sequence = useRef(0);
  useLayoutEffect(() => () => {
    ++sequence.current;
    saved.current = null;
  }, [lease, tab.id, tab.navId]);

  const begin = (): Claim | null => {
    const owner = useBrowserStore.getState();
    if (!ownsBlank(owner, tab)) return null;
    const previous = saved.current;
    if (previous && previous.tab.id === tab.id && previous.tab.navId === tab.navId
      && ownsBlank(previous.owner, previous.tab)) return previous;
    const seq = ++sequence.current;
    const revision = claimRevision(owner, tab, () => sequence.current === seq && ownsBlank(owner, tab));
    const claim = { owner, tab, revision };
    saved.current = claim;
    void revision.then((confirmed) => {
      // Unknown or refused: never repeat as a side effect of that reply.
      // A later deliberate edit or Enter can begin a fresh, checked claim.
      if (confirmed === null && saved.current === claim) saved.current = null;
    });
    return claim;
  };

  const confirm = async (claim: Claim, active: () => boolean): Promise<boolean> => {
    const current = () => active() && saved.current === claim && ownsBlank(claim.owner, claim.tab);
    const revision = await claim.revision;
    if (revision === null || !current()) return false;
    const projected = useBrowserStore.getState();
    if (!projected.snapshot || projected.snapshot.revision < revision || projected.snapshot.revision !== projected.revision) {
      await projected.refreshBrowserSnapshot();
    }
    const now = useBrowserStore.getState();
    return current() && !!now.snapshot && now.snapshot.revision >= revision && now.snapshot.revision === now.revision;
  };
  return { begin, confirm };
}
