import { selectedDirectory } from "../../lib/orchestration/localPlan";
import {
  allowDirectory, directoryHistory, dismissDirectory, inspectDirectory, validChoice,
  withdrawDirectory, type DirectoryChoice, type DirectoryReview,
} from "../../lib/orchestration/selectedDirectory";
import { useWorktreeReview, type WorktreePanel } from "./useWorktreeReview";

export type DirectoryPanel = WorktreePanel;

const initial = { names: false, recipient: false };
const empty = { relative: "", kind: "", maximum: "", clamped: false };

function choice(draft: typeof empty): DirectoryChoice | undefined {
  const maximum = Number(draft.maximum);
  const { relative, kind } = draft;
  const selected: DirectoryChoice | undefined = (kind === "regular-file" || kind === "directory")
    && String(maximum) === draft.maximum ? { relative, kind, maximum } : undefined;
  return selected && validChoice(selected) ? selected : undefined;
}

export function useSelectedDirectory(props: DirectoryPanel) {
  return useWorktreeReview<typeof empty, DirectoryChoice, DirectoryReview, typeof initial>(props, {
    action: selectedDirectory, empty, initial,
    choice, inspect: inspectDirectory, dismiss: dismissDirectory, complete: () => true,
    approved: (consent) => consent.names && consent.recipient,
    allow: (owner, view, consent) => allowDirectory(owner, view, consent.names, consent.recipient),
    withdraw: withdrawDirectory, history: directoryHistory,
  });
}
