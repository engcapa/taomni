import { AppProxyPanel } from "./AppProxyPanel";
import { useBrowserStore } from "../../stores/browserStore";
import type { BrowserBinding } from "../../lib/ipc/browserIdentity";

/** Settings tabs remain mounted behind the browser. A Core editor is bound to a
 * window, context and generation, not a directory revision or a pending choice.
 * Do not migrate a field draft, staged secret or leave approval to a new owner. */
function scopeKey(binding: BrowserBinding | null) {
  if (!binding) return "unbound";
  const { windowLabel, generation, context } = binding;
  return JSON.stringify([windowLabel, generation, context.kind, context.contextId,
    context.identityId ?? null, context.generation]);
}

export function ApplicationProxySettings({ testIdPrefix }: { testIdPrefix?: string } = {}) {
  const owner = useBrowserStore(state => scopeKey(state.identityBinding));
  return <AppProxyPanel key={owner} testIdPrefix={testIdPrefix} />;
}
