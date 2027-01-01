import { useEffect, useLayoutEffect, useState } from "react";
import { create } from "zustand";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";
import { linkMatch, noLinks, retainedLinks, type LinkFilter, type FeedRegistry } from "../../lib/orchestration/feedLinks";
import { visibleRegistry } from "../../stores/feedLinkOwner";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useWorkspacePlatformStore as workspace } from "../../stores/workspacePlatformStore";

// Both placements of the inbox belong to the same mounted Fleet view. Keep
// these controls across layout and Usage switches, never in profile storage.
interface FeedView {
  exact: string;
  links: LinkFilter;
  linksOpen: boolean;
  linksChanged: boolean;
  folded: ReadonlySet<string>;
  scrollTop: number;
  owner: number;
  reveal: number;
}

const empty = (owner: number): FeedView => ({
  exact: "", links: noLinks, linksOpen: false, linksChanged: false, folded: new Set(), scrollTop: 0, owner, reveal: 0,
});
export const useFeedView = create<FeedView>(() => empty(0));

export function runKey(id: string, run?: OrchestrationRun) {
  return JSON.stringify([id, run?.createdAtMs, run?.projectId]);
}

export function toggleRun(key: string) {
  useFeedView.setState((state) => {
    const folded = new Set(state.folded);
    if (!folded.delete(key)) folded.add(key);
    return { folded };
  });
}

export function chooseLink(index: FeedRegistry, field: keyof LinkFilter, value: string) {
  const state = fleet.getState();
  if (state.loading || visibleRegistry(state) !== index) return;
  if (value && !(field === "worktree" ? index.worktrees : index.pullRequests).has(value)) return;
  useFeedView.setState((current) => ({ links: { ...current.links, [field]: value }, linksChanged: false }));
}

export function revealRun(id: string, exact = "") {
  const key = runKey(id, fleet.getState().runs.find((row) => row.id === id));
  useFeedView.setState((state) => {
    const folded = new Set(state.folded);
    folded.delete(key);
    // The current Run shortcut composes with the other filters. An explicit
    // jump from another surface must reveal the requested task.
    return { exact, folded, scrollTop: 0, reveal: state.reveal + 1,
      ...(!exact && { links: noLinks, linksChanged: false }) };
  });
}

export function useFeedLifetime() {
  useLayoutEffect(() => {
    function clear() {
      useFeedView.setState((s) => empty(s.owner + 1));
      if (fleet.getState().searchQuery) fleet.getState().setSearchQuery("");
    }
    // Watch immediately, including a switch away and back within a single React update.
    const stopVault = vault.subscribe((next, prev) => {
      if (next.securityEpoch !== prev.securityEpoch || next.state !== prev.state ||
        next.transitionPending !== prev.transitionPending || next.requiresUnlock !== prev.requiresUnlock) clear();
    });
    const stopWorkspace = workspace.subscribe((next, prev) => {
      if (next.activeWorkspaceId !== prev.activeWorkspaceId) clear();
    });
    const stopFeed = fleet.subscribe((next, prev) => {
      if (next.generation !== prev.generation || next.windowLabel !== prev.windowLabel ||
        (prev.connected && !next.connected) || (prev.subscriptionId && !next.subscriptionId)) {
        clear();
        return;
      }
      const view = useFeedView.getState();
      if (next.feedRegistry !== prev.feedRegistry) {
        const index = visibleRegistry(fleet.getState());
        const links = retainedLinks(view.links, prev.feedRegistry, index);
        if (!index) useFeedView.setState({ links: noLinks, linksChanged: false, linksOpen: false });
        else if (links.worktree !== view.links.worktree || links.pullRequest !== view.links.pullRequest) {
          useFeedView.setState({ links, linksChanged: true });
        }
      }
      if (next.runs !== prev.runs && (view.folded.size || view.exact)) {
        const live = new Set(next.runs.map((run) => runKey(run.id, run)));
        const folded = new Set([...view.folded].filter((key) => live.has(key)));
        const prior = prev.runs.find((run) => run.id === view.exact.trim());
        if (prior && !live.has(runKey(prior.id, prior))) useFeedView.setState({ exact: "", folded, scrollTop: 0 });
        else if (folded.size !== view.folded.size) useFeedView.setState({ folded });
      }
      // Creation selects after refresh in both the atomic and legacy workflows.
      // Snapshot fallbacks and ordinary clicks within the filtered Run keep the filter.
      if (next.tasks === prev.tasks && next.selectedTaskId !== prev.selectedTaskId &&
        next.page === "feed" && next.filter === "all" && !next.searchQuery && !next.newRunOpen) {
        const task = next.tasks.find((row) => row.id === next.selectedTaskId);
        if (task && ((view.exact && view.exact.trim() !== task.runId) || prev.newRunOpen ||
          !linkMatch(next.feedRegistry, view.links, task.id))) revealRun(task.runId);
      }
    });
    return () => {
      stopVault();
      stopWorkspace();
      stopFeed();
      clear();
    };
  }, []);
}

// Empty values take effect immediately, including when an owner change clears the fields.
export function useFeedQuery(input: string, composing: boolean) {
  const [applied, setApplied] = useState(input);
  useEffect(() => {
    if (!input) { setApplied(""); return; }
    if (input === applied || composing) return;
    const timeout = window.setTimeout(() => setApplied(input), 150);
    return () => clearTimeout(timeout);
  }, [input, applied, composing]);
  return input ? applied : "";
}
