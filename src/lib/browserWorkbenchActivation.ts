// Keep explicit browser entry requests in this desktop window. A new tab
// already starts on its pages, so there is no queue or replay across owners.
const requests = new EventTarget();

export function requestBrowserWorkbench(tabId: string) {
  requests.dispatchEvent(new Event(tabId));
}

export function browserWorkbenchRequests(tabId: string, current: () => boolean, lifetime: AbortSignal) {
  return (showPages: () => void) => {
    const activate = () => {
      if (!lifetime.aborted && current()) showPages();
    };
    requests.addEventListener(tabId, activate, { signal: lifetime });
    return () => requests.removeEventListener(tabId, activate);
  };
}
