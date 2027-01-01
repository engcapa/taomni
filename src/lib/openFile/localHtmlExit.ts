/** A WebView reviews its own editor buffers. Native events contain no paths,
 * versions or decisions. A matching native claim is required in every round.
 */
import { create } from "zustand";
import { localHtmlExitIpc, type HtmlExitClaim } from "../ipc/localHtmlExit";
import { isTauriRuntime } from "../runtime";
import { dropOfflineExit, holdOfflineExit } from "./exitDecisions";
import { reviewHtmlExit, type HtmlExitReview } from "./localHtmlClose";
import {
  abortHtmlPrompt, beginOperation, endOperation, useHtmlClosePromptStore,
} from "./localHtmlClosePrompt";
import { orderedHtmlReferences, type LocalHtmlOwner } from "./localHtmlOwner";
import { offlineHtml } from "./offlineHtml";

interface Holding {
  operationId: string;
  unsubscribe: () => void;
  review?: HtmlExitReview;
  checked: boolean;
  prompt?: number;
}

export const useOfflineExit = create<{ held?: string }>(() => ({}));

/** Main already holds the shared close coordinator during this transition.
 * A detached window takes its own mutex before showing any prompt. */
export class HtmlExitParticipant {
  private active?: Holding;
  private disposed = false;
  private lastAbort?: string;

  constructor(private owner: LocalHtmlOwner, private detached: boolean) {}

  private matches(claim: HtmlExitClaim): boolean {
    const references = orderedHtmlReferences(this.owner.getSnapshot());
    const versions = new Map(claim.documents.map(doc => [doc.id, doc.generation]));
    return versions.size > 0 && versions.size === references.length && versions.size === claim.documents.length
      && references.every(doc => versions.get(doc.id) === doc.generation);
  }

  async respond(claim: HtmlExitClaim): Promise<boolean> {
    const { operationId, round } = claim;
    if (this.disposed || !operationId || operationId === this.lastAbort || !this.matches(claim)) return false;
    if (round === "review") {
      if (this.active || useHtmlClosePromptStore.getState().active || (this.detached && !beginOperation("exit"))) {
        return false;
      }
      const snapshot = this.owner.getSnapshot();
      const held: Holding = {
        operationId, checked: false,
        unsubscribe: this.owner.subscribe(() => {
          if (this.active === held && this.owner.getSnapshot() !== snapshot) this.release(operationId);
        }),
      };
      this.active = held;
      try {
        const reviewing = reviewHtmlExit(this.owner, claim.documents, () => this.active === held && !this.disposed);
        const prompt = useHtmlClosePromptStore.getState();
        if (prompt.active) held.prompt = prompt.operationId;
        const review = await reviewing;
        if (!review?.current()) return false;
        held.review = review;
        holdOfflineExit(operationId, review.discards);
        useOfflineExit.setState({ held: operationId });
        return true;
      } finally {
        if (!held.review && this.active === held) this.release(operationId);
      }
    }
    const held = this.active;
    if (!held || held.operationId !== operationId || !held.review?.current()) return false;
    if (round === "check" && !held.checked) {
      held.checked = true;
      return true;
    }
    if (round !== "commit" || !held.checked) return false;
    try { return held.review.commit(); }
    finally { this.release(operationId); }
  }

  current(operationId: string): boolean {
    return !this.disposed && this.active?.operationId === operationId && !!this.active.review?.current();
  }

  release(operationId: string): void {
    const held = this.active;
    if (!held || held.operationId !== operationId) return;
    this.active = undefined;
    held.unsubscribe();
    const prompt = useHtmlClosePromptStore.getState();
    if (prompt.active && prompt.operationId === held.prompt) abortHtmlPrompt();
    dropOfflineExit(operationId);
    if (useOfflineExit.getState().held === operationId) useOfflineExit.setState({ held: undefined });
    if (this.detached) endOperation();
  }

  dispose(): void {
    this.disposed = true;
    if (this.active) this.release(this.active.operationId);
  }

  async listen(): Promise<() => void> {
    const stop = await localHtmlExitIpc.listen(
      notice => { void this.answer(notice); },
      operationId => {
        this.lastAbort = operationId;
        this.release(operationId);
      },
    );
    return () => { stop(); this.dispose(); };
  }

  private async answer(notice: string): Promise<void> {
    if (this.disposed) return;
    const instance = this.owner.exitInstance();
    if (!instance) return;
    let claim: HtmlExitClaim;
    try { claim = await localHtmlExitIpc.claim(instance, notice); }
    catch { return; }
    let accepted = false;
    try {
      accepted = !this.disposed && this.owner.exitInstance() === instance && await this.respond(claim);
    } catch { /* Reject a changed draft or unmounted owner. */ }
    try { await localHtmlExitIpc.answer(instance, notice, accepted); }
    catch { this.release(claim.operationId); }
  }
}

export interface OfflineApproval {
  current(): boolean;
  release(): Promise<void>;
  finalize(): Promise<void>;
}

export async function prepareOfflineExit(operationId: string): Promise<OfflineApproval | null> {
  if (!operationId) return null;
  const native = isTauriRuntime();
  const participant = new HtmlExitParticipant(offlineHtml, false);
  const initial = offlineHtml.getSnapshot();
  if (initial.covered) {
    if (native) await localHtmlExitIpc.release(operationId).catch(() => undefined);
    return null;
  }
  const documents = orderedHtmlReferences(initial).map(({ id, generation }) => ({ id, generation }));
  let stop = () => participant.dispose();
  let finished = false;
  const current = () => !finished && (documents.length
    ? participant.current(operationId)
    : offlineHtml.getSnapshot() === initial);
  const release = async () => {
    if (finished) return;
    finished = true;
    stop();
    if (native) await localHtmlExitIpc.release(operationId).catch(() => undefined);
  };
  try {
    if (native) {
      stop = await participant.listen();
      await localHtmlExitIpc.review(operationId);
    } else if (documents.length) {
      await participant.respond({ operationId, documents, round: "review" });
    }
    if (!current()) {
      await release();
      return null;
    }
    return {
      current,
      release,
      async finalize() {
        if (finished) return;
        try {
          // A real native commit has already waited for each window's
          // authenticated final receipt before resolving the exit IPC.
          if (!native && documents.length && current()
            && await participant.respond({ operationId, documents, round: "check" })) {
            await participant.respond({ operationId, documents, round: "commit" });
          }
        } finally {
          finished = true;
          stop();
        }
      },
    };
  } catch {
    await release();
    return null;
  }
}
