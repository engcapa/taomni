/**
 * Temporary bridge for the old browser's application-proxy impact and editor
 * ownership. Keep the exact legacy scope/review until Phase 0 removes its
 * runtime; neither Core settings page nor Core transaction knows that engine.
 */
import { useEffect, useRef } from "react";
import { useBrowserStore } from "../../stores/browserStore";
import type { BrowserBinding } from "../../lib/ipc/browserIdentity";
import { browserAppProxyPreflight } from "../../lib/ipc/browser";
import { requestLeaveConfirmation } from "../../lib/browser/closeCoordinator";
import {
  cancelOwnedLeaveConfirmation,
  type BrowserLeavePromptRequest,
} from "../../lib/browser/closePromptStore";
import type { AppProxyReview } from "./appProxyChange";

/** A draft, staged secret or approval must not follow a replacement owner. */
function scopeKey(binding: BrowserBinding | null): string {
  if (!binding) return "unbound";
  const { windowLabel, generation, context } = binding;
  return JSON.stringify([windowLabel, generation, context.kind, context.contextId,
    context.identityId ?? null, context.generation]);
}

export function useLegacyAppProxyOwnerKey(): string {
  return useBrowserStore(state => scopeKey(state.identityBinding));
}

export function useLegacyAppProxyReview(): AppProxyReview {
  const own = useRef<BrowserLeavePromptRequest | null>(null);
  useEffect(() => () => {
    if (own.current) cancelOwnedLeaveConfirmation(own.current);
    own.current = null;
  }, []);
  return {
    preflight: browserAppProxyPreflight,
    async review(impact) {
      const request: BrowserLeavePromptRequest = {
        intent: "switch",
        leave: impact.items,
        platformLeaveSupported: impact.platformLeaveSupported,
        generic: impact.state === "unknown",
        reloadCount: impact.rebuildViews.length,
      };
      own.current = request;
      try { return await requestLeaveConfirmation(request); }
      finally { if (own.current === request) own.current = null; }
    },
  };
}
