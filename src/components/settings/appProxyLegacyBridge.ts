/** The removable online-page adapter is loaded only when the actual legacy
 * runtime reports impact. Ordinary Settings and embedded proxy editors never
 * need a Browser store, lease or mounted leave UI. */
import { useEffect, useRef } from "react";
import { browserAppProxyPreflight } from "../../lib/ipc/browser";
import type { BrowserLeavePromptRequest } from "../../lib/browser/closePromptStore";
import type { AppProxyReview } from "./appProxyChange";

interface Pending {
  cancel?: () => void;
}

export function useLegacyAppProxyReview(): AppProxyReview {
  const own = useRef<Pending | null>(null);
  useEffect(() => () => {
    own.current?.cancel?.();
    own.current = null;
  }, []);
  return {
    preflight: browserAppProxyPreflight,
    async review(impact) {
      if (own.current) return false;
      const request: BrowserLeavePromptRequest = {
        intent: "switch",
        leave: impact.items,
        platformLeaveSupported: impact.platformLeaveSupported,
        generic: impact.state === "unknown" || (!impact.items.length && !impact.rebuildViews.length),
        reloadCount: impact.rebuildViews.length,
      };
      const pending: Pending = {};
      own.current = pending;
      try {
        const [{ requestLeaveConfirmation }, { cancelOwnedLeaveConfirmation }] = await Promise.all([
          import("../../lib/browser/closeCoordinator"),
          import("../../lib/browser/closePromptStore"),
        ]);
        if (own.current !== pending) return false;
        pending.cancel = () => cancelOwnedLeaveConfirmation(request);
        return await requestLeaveConfirmation(request);
      } finally {
        if (own.current === pending) own.current = null;
      }
    },
  };
}
