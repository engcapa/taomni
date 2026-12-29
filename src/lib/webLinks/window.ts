// React portals in LiveWindow retain the main JavaScript realm. Capture
// that child at the gesture, before any IPC can change the focused window.
interface Owner {
  child: Window;
  host: HTMLElement;
  lifetime: AbortController;
}

const owners = new Set<Owner>();

export function registerLinkWindow(child: Window, host: HTMLElement): () => void {
  const owner = { child, host, lifetime: new AbortController() };
  owners.add(owner);
  return () => {
    owners.delete(owner);
    owner.lifetime.abort();
  };
}

export function captureLinkWindow() {
  for (const owner of owners) {
    try {
      if (owner.child.closed || !owner.child.document.hasFocus()) continue;
      const childDocument = owner.child.document;
      return {
        document: childDocument,
        lifetime: owner.lifetime.signal,
        current: () => owners.has(owner) && !owner.child.closed && owner.host.isConnected &&
          owner.host.ownerDocument === childDocument && owner.child.document === childDocument,
      };
    } catch {
      // An inaccessible page cannot initiate a trusted link selection.
      return { document, current: () => false };
    }
  }
  const initial = document;
  return { document: initial, current: () => !window.closed && document === initial };
}
