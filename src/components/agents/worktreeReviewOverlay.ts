import { createContext } from "react";

type ReviewOverlay = {
  blocked(): boolean;
  subscribe(listener: () => void): () => void;
};

// Automation is local to an Agents view, not the orchestration store. The
// selected-list and include-graph reviews alone observe this synchronous
// boundary so a batched modal opening cannot preserve an old decision.
export const WorktreeReviewOverlay = createContext<ReviewOverlay | null>(null);

export function createWorktreeReviewOverlay() {
  const listeners = new Set<() => void>();
  let blocked = false;
  return {
    blocked: () => blocked,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    setBlocked(next: boolean) {
      if (blocked === next) return;
      blocked = next;
      for (const listener of listeners) listener();
    },
  };
}
