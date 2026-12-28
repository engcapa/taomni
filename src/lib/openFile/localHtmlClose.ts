/** Save and discard decisions belong to an exact set of offline previews.
 * Never make a discard permanent before the native owner commits the move
 * or close. A selection shared with another tab retains its editor.
 */
import { useDocumentStore } from "../../stores/documentStore";
import type { LocalHtmlReference } from "../ipc/localHtml";
import { viewerReleaseTemp } from "../viewer";
import {
  beginOperation, captureReturnFocus, closePrompt, decisionError, endOperation, nextOperationId,
  useHtmlClosePromptStore, waitForDecision, type DirtyHtmlDocument, type HtmlCloseIntent,
} from "./localHtmlClosePrompt";
import { orderedHtmlReferences, type LocalHtmlOwner, type ViewerSnapshot } from "./localHtmlOwner";
import { resetLocalHtmlTabUiState, stashLocalHtmlTransferUiState } from "./localHtmlTransferState";
import { documentPathKey } from "./pathIdentity";

interface Review {
  selected: readonly LocalHtmlReference[];
  files: Map<string, LocalHtmlReference>;
  revisions: Map<string, number | undefined>;
  entries: DirtyHtmlDocument[];
  discard: Set<string>;
}

function collect(snapshot: ViewerSnapshot, ids: ReadonlySet<string>): Review {
  const all = orderedHtmlReferences(snapshot);
  const selected = all.filter(doc => ids.has(doc.id));
  const remaining = new Set(all.filter(doc => !ids.has(doc.id)).map(doc => documentPathKey(doc.path)));
  const files = new Map<string, LocalHtmlReference>();
  const revisions = new Map<string, number | undefined>();
  const entries = new Map<string, DirtyHtmlDocument>();
  const { documents } = useDocumentStore.getState();
  for (const ref of selected) {
    const key = documentPathKey(ref.path);
    if (remaining.has(key)) continue;
    const doc = documents[key];
    files.set(key, ref);
    revisions.set(key, doc?.revision);
    if (!doc?.dirty) continue;
    const existing = entries.get(key);
    if (existing) {
      existing.tabIds.push(ref.id);
      continue;
    }
    const reason = ref.readOnlyReason ?? doc.readOnlyReason;
    const readOnly = Boolean(reason || doc.readOnly);
    entries.set(key, {
      tabId: ref.id, tabIds: [ref.id], key, path: ref.path, name: ref.name, source: ref.source,
      editVersion: doc.revision, conflict: Boolean(doc.external), readOnly, canSave: !readOnly,
      readOnlyReason: reason || undefined,
    });
  }
  return { selected, files, revisions, entries: [...entries.values()], discard: new Set() };
}

function assertCurrent(review: Review, current: () => boolean): void {
  const store = useDocumentStore.getState();
  if (!current() || [...review.revisions].some(([key, revision]) => {
    const doc = store.documents[key];
    return doc?.revision !== revision || doc?.saving || doc?.loading;
  })) throw { code: "STALE_OWNER", detailId: "preview-generation" };
}

async function decisions(review: Review, intent: HtmlCloseIntent, current: () => boolean): Promise<boolean> {
  const { entries } = review;
  const operationId = nextOperationId();
  const prompt = useHtmlClosePromptStore;
  const returnFocus = captureReturnFocus();
  try {
    for (const [index, entry] of entries.entries()) {
      assertCurrent(review, current);
      prompt.setState({
        active: true, operationId, intent, entries, index, pending: null, error: null, returnFocus,
      });
      for (;;) {
        const decision = await waitForDecision();
        if (decision === "cancel" || prompt.getState().operationId !== operationId) return false;
        assertCurrent(review, current);
        const doc = useDocumentStore.getState().documents[entry.key];
        if (!doc?.dirty || doc.revision !== entry.editVersion) return false;
        if (decision === "discard") {
          review.discard.add(entry.key);
          break;
        }
        if (doc.readOnly || !entry.canSave) {
          prompt.setState({ pending: null, error: { kind: "readOnly" } });
          continue;
        }
        try {
          await useDocumentStore.getState().save(entry.path);
        } catch (error) {
          if (prompt.getState().operationId !== operationId || !current()) return false;
          prompt.setState({ pending: null, error: decisionError(entry.path, error) });
          continue;
        }
        if (prompt.getState().operationId !== operationId) return false;
        assertCurrent(review, current);
        if (useDocumentStore.getState().documents[entry.key]?.dirty !== false) return false;
        break;
      }
    }
    assertCurrent(review, current);
    return true;
  } finally {
    if (prompt.getState().operationId === operationId) closePrompt();
  }
}

function release(review: Review, transferred: boolean): void {
  for (const doc of review.selected) resetLocalHtmlTabUiState(doc.id);
  for (const [key, ref] of review.files) {
    const store = useDocumentStore.getState();
    const version = review.revisions.get(key);
    if (review.discard.has(key) && version !== undefined && !store.discardIfVersion(ref.path, version)) continue;
    const current = useDocumentStore.getState().documents[key];
    if (current?.dirty || current?.saving || current?.loading) continue;
    const temporary = ref.source === "remote-temp" || ref.source === "mail-attachment";
    if (transferred && (temporary || ref.readOnlyReason)) continue;
    if (current) store.release(ref.path);
    else if (temporary) void viewerReleaseTemp(ref.path).catch(() => undefined);
  }
}

export async function closeHtmlSelection(
  owner: LocalHtmlOwner, snapshot: ViewerSnapshot, ids: readonly string[],
  intent: "close" | "transfer", onCommit?: (committing: boolean) => void,
): Promise<boolean> {
  if (!ids.length || owner.getSnapshot() !== snapshot || !beginOperation(intent)) return false;
  try {
    const review = collect(snapshot, new Set(ids));
    if (review.selected.length !== ids.length) return false;
    const current = () => owner.getSnapshot() === snapshot;
    if (!await decisions(review, intent, current)) return false;
    assertCurrent(review, current);
    onCommit?.(true);
    if (intent === "transfer") {
      const rollback = stashLocalHtmlTransferUiState(ids);
      try {
        await owner.detach(snapshot, ids);
      } catch (error) {
        rollback();
        throw error;
      }
    } else {
      await owner.closeMany(review.selected);
    }
    release(review, intent === "transfer");
    return true;
  } finally {
    onCommit?.(false);
    endOperation();
  }
}
