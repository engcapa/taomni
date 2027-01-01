/** A consumer can invalidate an old Settings editor. It cannot issue an edit,
 * choose the next owner, submit a decision or receive any proxy fields. */
let revision = 0;
const listeners = new Set<() => void>();

export const appProxyRevision = () => revision;

export function observeAppProxyOwner(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function retireAppProxyEditor() {
  revision++;
  for (const listener of listeners) listener();
}
