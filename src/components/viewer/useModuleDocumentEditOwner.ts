import { useEffect, useState, useSyncExternalStore } from "react";
import { documentPathKey } from "../../lib/openFile/pathIdentity";

// A document can have a tab in several hosts. Keep the editor with its first
// live owner so switching hosts never drops an unsaved document or undo stack.
const editors = new Map<string, Set<symbol>>();
const listeners = new Set<() => void>();
function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function useModuleDocumentEditOwner(path: string, slug: string, eligible: boolean): boolean | undefined {
  const [owner] = useState(() => Symbol());
  const key = `${slug}:${documentPathKey(path)}`;
  useEffect(() => {
    if (!eligible) return;
    const queue = editors.get(key) ?? new Set<symbol>();
    queue.add(owner);
    editors.set(key, queue);
    listeners.forEach((listener) => listener());
    return () => {
      queue.delete(owner);
      if (!queue.size) editors.delete(key);
      listeners.forEach((listener) => listener());
    };
  }, [eligible, key, owner]);
  return useSyncExternalStore(subscribe, () => {
    if (!eligible) return false;
    const queue = editors.get(key);
    if (queue?.has(owner)) return queue.values().next().value === owner;
  });
}
