import type { Terminal } from "@xterm/xterm";

// The addon is installed before term.open(). Bind the element when the user
// acts, and retain both identities until the Core link decision completes.
const registrations = new WeakMap<Terminal, AbortController>();

export function registerTerminalLinkOwner(term: Terminal): AbortController {
  registrations.get(term)?.abort();
  const lifetime = new AbortController();
  registrations.set(term, lifetime);
  return lifetime;
}

export function captureTerminalLinkOwner(term: Terminal) {
  const element = term.element;
  const lifetime = registrations.get(term);
  return {
    signal: lifetime?.signal,
    isValid: () => !!element?.isConnected && term.element === element &&
      registrations.get(term) === lifetime && !lifetime?.signal.aborted,
  };
}
