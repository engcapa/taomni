/** TASK-01G removes this legacy observer alongside the Browser store. A
 * committed identity change retires pending UI work even if the new identity
 * currently has no live pages. Failed switch attempts do not lose typing. */
import { retireAppProxyEditor } from "../appProxyLifecycle";
import type { BrowserBinding } from "../ipc/browserIdentity";

function scope(binding: BrowserBinding | null) {
  if (!binding) return null;
  const { windowLabel, generation, context } = binding;
  return JSON.stringify([windowLabel, generation, context.kind, context.contextId,
    context.identityId ?? null, context.generation]);
}

export function observeLegacyProxyBinding(
  current: { identityBinding: BrowserBinding | null },
  previous: { identityBinding: BrowserBinding | null },
): void {
  if (current.identityBinding !== previous.identityBinding &&
    scope(current.identityBinding) !== scope(previous.identityBinding)) {
    retireAppProxyEditor();
  }
}
