/** Browser workbench only. Drafts are never serialized to a tab locator.
 * Importing this contract does not authorize navigation or an IPC request. */
export type BrowserDraft = { id: string; draft: string; pinned: boolean };
export interface DraftBatch {
  host: string;
  identity: string;
  selected: string;
  tabs: BrowserDraft[];
}
export interface DraftChild {
  initial: DraftBatch;
  subscribe: (capture: () => DraftBatch | undefined) => () => void;
}
export type OpenDrafts = (
  batch: DraftBatch, adopted: () => boolean, restore: (batch: DraftBatch) => boolean, signal: AbortSignal,
) => Promise<void>;
