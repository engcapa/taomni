import { createContext } from "react";

export type ReviewOverlay = {
  blocked(): boolean;
  subscribe(listener: () => void): () => void;
};

// Automation and actual compact-detail visibility are local to an Agents
// view. Selected-list, include-graph and local-chat reviews observe this
// boundary explicitly; a hidden or covered detail cannot retain its old review.
export const WorktreeReviewOverlay = createContext<ReviewOverlay | null>(null);

export function createWorktreeReviewOverlay(detailHidden: () => boolean = () => false) {
  const listeners = new Set<() => void>();
  let automationBlocked = false;
  function notify() {
    for (const listener of listeners) listener();
  }
  return {
    blocked: () => automationBlocked || detailHidden(),
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    setBlocked(next: boolean) {
      if (automationBlocked === next) return;
      automationBlocked = next;
      notify();
    },
    // Store changes already notify each review's owner guard. Media query
    // changes also need to notify it even if the task itself is unchanged.
    visibilityChanged: notify,
  };
}
