/**
 * Application-exit preflight coordinator (review S03; extracted from
 * closeCoordinator.ts). Core freezes the main window, every detached window and
 * hidden groups; each original window resolves its local documents and leave
 * confirmations; exit commits only after every window accepts. Deferred
 * discards are applied only after `exitApp` commits.
 */
import {
  browserExitCancel,
  browserExitCommit,
  browserExitFinalizeAck,
  browserExitPrepare,
  listenBrowserExitStatus,
  type BrowserExitRequestEvent,
  type BrowserExitStatusEvent,
  type LocalDocDecision,
  type LocalDocSnapshot,
} from "../ipc/browser";
import { freezeExitEditors, thawExitEditors } from "./exitEditors";
import { holdBrowserExit, dropBrowserExit } from "../openFile/exitDecisions";
import { documentPathKey } from "../openFile/pathIdentity";
import { useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import { applyDiscardIntents, makeDiscardIntent, type DiscardIntent } from "./closeDiscard";
import {
  abortPendingPrompts,
  captureReturnFocus,
  closeLeavePrompt,
  closePrompt,
  decisionError,
  requestLeaveConfirmation,
  restoreBrowserPageFocus,
  useBrowserClosePromptStore,
  waitForDecision,
  type DirtyBrowserDocument,
} from "./closePromptStore";
import {
  beginOperation,
  endOperation,
  errorDetailOf,
  nextOperationId,
  orderedTabs,
  COMMIT_ATTEMPTS,
  MAX_RESTARTS,
  type CoreClosePrepareResult,
  type CoreExitCommitResult,
  type CoreExitPrepareResult,
} from "./closeProtocol";
import { collectLocalDocSnapshots } from "./closeResources";
import {
  buildExitDocManifest,
  buildExitPageManifest,
  manifestStillValid,
  pagesStillValid,
  type ExitDocManifest,
  type ExitPages,
} from "./exitGuardManifest";
import {
  buildPromptEntries,
  confirmCommitLeave,
  needsGenericImpactWarning,
  runCloseFlow,
} from "./closeCoordinator";

interface PendingExitDiscards {
  batchId: string;
  intents: DiscardIntent[];
}
interface ExitMonitorState {
  operationId: string;
  pending: Set<string>;
  approved: Set<string>;
  aborted: boolean;
  reason: string | null;
  waiters: Set<() => void>;
}
let exitPendingDiscards: PendingExitDiscards | null = null;
let childExitBatchId: string | null = null;
let exitGuardHeld: {
  operationId: string;
  manifest: ExitDocManifest;
  pages: ExitPages | null;
  aborted: boolean;
} | null = null;
let childApprovalWatcher: (() => void) | null = null;
let exitMonitor: ExitMonitorState | null = null;
let collectingEarlyStatus: BrowserExitStatusEvent[] | null = null;
let exitStatusListener: Promise<void> | null = null;
const EXIT_WAIT_TIMEOUT_MS = 120_000;

/** Record discard intents chosen during exit; bound to one Core exit batch. */
export function queueExitDiscardIntents(batchId: string, intents: readonly DiscardIntent[]): void {
  if (!batchId) return;
  if (exitPendingDiscards?.batchId === batchId) {
    exitPendingDiscards.intents.push(...intents);
    return;
  }
  exitPendingDiscards = { batchId, intents: [...intents] };
}

/** Test hook: drop pending prompts/monitor state for an exit batch. */
export function resetExitCoordinatorForTests(): void {
  exitPendingDiscards = null;
  childExitBatchId = null;
  dropBrowserExit();
  exitGuardHeld = null;
  exitMonitor = null;
  exitStatusListener = null;
  childApprovalWatcher?.();
  childApprovalWatcher = null;
}

export function finalizeBrowserExitDiscards(batchId?: string): void {
  const pending = exitPendingDiscards;
  if (!pending) return;
  if (batchId !== undefined && pending.batchId !== batchId) return;
  exitPendingDiscards = null;
  if (pending.intents.length > 0) applyDiscardIntents(pending.intents, { remainingKeys: new Set() });
}

/** Drop exit discard intents when a later exit step is cancelled. */
export function cancelBrowserExitDiscards(): void {
  exitPendingDiscards = null;
}

/** Re-check the frozen main-window document and page manifests right before exit commit. */
export function verifyBrowserExitGuard(): boolean {
  if (!exitGuardHeld) return false;
  if (exitGuardHeld.aborted) return false;
  if (!manifestStillValid(exitGuardHeld.manifest)) return false;
  if (!pagesStillValid(exitGuardHeld.pages)) return false;
  if (exitMonitor?.aborted) return false;
  return true;
}

async function acknowledgeExitFinalize(operationId: string, receiptId?: string): Promise<void> {
  if (!operationId) return;
  try {
    if (typeof browserExitFinalizeAck === "function") await browserExitFinalizeAck(operationId, receiptId);
  } catch {
    /* best effort: Core also bounds the wait */
  }
}

// ── App-exit batch (review S03) ────────────────────────────────────────────

function resetExitMonitor(): void {
  const monitor = exitMonitor;
  exitMonitor = null;
  if (!monitor) return;
  for (const waiter of [...monitor.waiters]) waiter();
}

function notifyExitMonitor(): void {
  const monitor = exitMonitor;
  if (!monitor) return;
  for (const waiter of [...monitor.waiters]) {
    monitor.waiters.delete(waiter);
    waiter();
  }
}

function setupExitMonitor(operationId: string, pending: readonly string[]): void {
  resetExitMonitor();
  exitMonitor = {
    operationId,
    pending: new Set(pending.filter((window) => window !== "main")),
    approved: new Set(),
    aborted: false,
    reason: null,
    waiters: new Set(),
  };
}

function waitForExitMonitor(): Promise<void> {
  const monitor = exitMonitor;
  if (!monitor || monitor.aborted || monitor.pending.size === 0) return Promise.resolve();
  return new Promise((resolve) => {
    let settled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = () => {
      if (settled) return;
      settled = true;
      if (timer !== undefined) clearTimeout(timer);
      monitor.waiters.delete(finish);
      resolve();
    };
    timer = setTimeout(() => {
      monitor.aborted = true;
      monitor.reason = "exit-window-timeout";
      notifyExitMonitor();
    }, EXIT_WAIT_TIMEOUT_MS);
    monitor.waiters.add(finish);
    if (monitor.aborted || monitor.pending.size === 0) finish();
  });
}

function ensureExitStatusListener(): Promise<void> {
  if (!exitStatusListener) {
    exitStatusListener = Promise.resolve()
      .then(() => {
        if (typeof listenBrowserExitStatus !== "function") return undefined;
        return listenBrowserExitStatus(handleBrowserExitStatus);
      })
      .then(() => undefined)
      .catch(() => undefined);
  }
  return exitStatusListener;
}

/** Main-orchestrated exit status events (also used by detached windows for abort). */
export function handleBrowserExitStatus(event: BrowserExitStatusEvent): void {
  const operationId = event.operationId;
  const monitor = exitMonitor;
  if (collectingEarlyStatus && !monitor && ["approved", "cancelled", "failed", "aborted"].includes(event.status)) {
    if (collectingEarlyStatus.length < 256) collectingEarlyStatus.push(event);
  }
  const activeBatchIds = new Set<string>();
  if (operationId) {
    if (monitor) activeBatchIds.add(monitor.operationId);
    if (exitPendingDiscards) activeBatchIds.add(exitPendingDiscards.batchId);
    if (exitGuardHeld) activeBatchIds.add(exitGuardHeld.operationId);
    if (childExitBatchId) activeBatchIds.add(childExitBatchId);
  }
  const matchesActive = Boolean(operationId) && activeBatchIds.has(operationId);
  if (event.status === "checking") {
    if (matchesActive && event.receiptId && (childExitBatchId === operationId || verifyBrowserExitGuard())) {
      freezeExitEditors(operationId);
      void acknowledgeExitFinalize(operationId, event.receiptId);
    }
    return;
  }
  if (matchesActive && event.status !== "approved") thawExitEditors();
  if (event.status === "finalized") {
    // Empty or unrelated batch ids can never release a newer batch's drafts.
    if (!matchesActive || (exitPendingDiscards && exitPendingDiscards.batchId !== operationId)) return;
    if (childExitBatchId === operationId) {
      childApprovalWatcher?.();
      childApprovalWatcher = null;
    }
    finalizeBrowserExitDiscards(operationId);
    if (exitGuardHeld?.operationId === operationId) {
      dropBrowserExit();
      exitGuardHeld = null;
      endOperation();
    }
    if (childExitBatchId === operationId) { stopChildApproval(); childExitBatchId = null; }
    void acknowledgeExitFinalize(operationId, event.receiptId);
    return;
  }
  if (event.status === "aborted" && event.sourceWindow === "main") {
    if (!matchesActive) return;
    if (exitGuardHeld?.operationId === operationId) exitGuardHeld.aborted = true;
    abortPendingPrompts();
    closePrompt();
    closeLeavePrompt();
    cancelBrowserExitDiscards();
    if (childExitBatchId === operationId) { stopChildApproval(); childExitBatchId = null; }
    if (monitor && monitor.operationId === operationId) {
      monitor.aborted = true;
      monitor.reason = event.reason ?? "aborted";
      monitor.pending.clear();
      notifyExitMonitor();
    }
    return;
  }
  if (!operationId) return;
  if (monitor && operationId === monitor.operationId) {
    if (event.status === "approved") {
      monitor.approved.add(event.sourceWindow);
      monitor.pending.delete(event.sourceWindow);
    } else {
      monitor.aborted = true;
      monitor.reason = event.reason ?? event.status;
      monitor.pending.clear();
    }
    notifyExitMonitor();
  }
  // Any abort/cancel/fail invalidates the held guard so a late retry cannot
  // commit against stale local approvals.
  if (
    matchesActive
    && (event.status === "cancelled" || event.status === "failed" || event.status === "aborted")
    && exitGuardHeld?.operationId === operationId
  ) {
    exitGuardHeld.aborted = true;
  }
  // A detached window whose prompt is still open is told to unwind when
  // another window cancels/fails the exit batch.
  if (
    matchesActive
    && event.sourceWindow !== event.window
    && (event.status === "cancelled" || event.status === "failed" || event.status === "aborted")
  ) {
    abortPendingPrompts();
    closePrompt();
    closeLeavePrompt();
    cancelBrowserExitDiscards();
    if (childExitBatchId === operationId) { stopChildApproval(); childExitBatchId = null; }
  }
}

async function broadcastExitStatus(
  operationId: string,
  status: "aborted" | "finalized",
  windowLabel = "main",
  sourceWindow = "main",
): Promise<void> {
  try {
    const { emit } = await import("@tauri-apps/api/event");
    await emit("browser://exit-status", {
      operationId,
      window: windowLabel,
      sourceWindow,
      status,
      remaining: [],
    });
  } catch {
    /* best effort; Core status events also reach detached windows */
  }
}

/** Collect main-window docs even when the browser surface is unmounted. */
function collectExitMainDocs(): LocalDocSnapshot[] {
  const state = useBrowserStore.getState();
  const visible = state.status === "ready" && state.snapshot
    ? collectLocalDocSnapshots(orderedTabs(state.snapshot).map((tab) => tab.id), state.snapshot) : [];
  // The same main editor still owns unsaved buffers from suspended identities.
  // Core matches these only to its frozen local tab paths; other viewer buffers
  // stay with their own exit guard. No private child editor is read here.
  const known = new Set(visible.map((doc) => documentPathKey(doc.path)));
  return [...visible, ...Object.values(useDocumentStore.getState().documents)
    .filter((doc) => doc.kind === "html" && doc.dirty && !known.has(documentPathKey(doc.path)))
    .map((doc) => ({ tabId: "", path: doc.path, editVersion: doc.revision,
      dirty: true, readOnly: doc.readOnly, decision: "none" as const }))];
}

interface ExitDocOutcome {
  status: "decided" | "cancelled" | "changed";
  decisions: LocalDocDecision[];
  discardIntents: DiscardIntent[];
}

/** Resolve dirty local documents for the main window's exit preflight. */
async function runExitDocDecisions(
  prepared: CoreExitPrepareResult,
  entries: DirtyBrowserDocument[],
  operationId: number,
  manifest: ExitDocManifest,
): Promise<ExitDocOutcome> {
  const decisions: LocalDocDecision[] = [];
  const discardIntents: DiscardIntent[] = [];
  if (entries.length === 0) return { status: "decided", decisions, discardIntents };
  const pendingMap = () => new Map(discardIntents.map((intent) => [intent.key, intent.editVersion] as const));
  const validate = (index: number): boolean => {
    const documents = useDocumentStore.getState().documents;
    const pending = pendingMap();
    const expected = entries.slice(index);
    const expectedByKey = new Map(expected.map((entry) => [entry.key, entry] as const));
    const seen = new Set<string>();
    for (const item of prepared.items) {
      if (!item.local) continue;
      const key = documentPathKey(item.local.path);
      const document = documents[key];
      if (!document?.dirty) continue;
      if (pending.get(key) === document.revision) continue;
      const entry = expectedByKey.get(key);
      if (!entry || entry.editVersion !== document.revision || Boolean(document.external) !== entry.conflict) {
        return false;
      }
      seen.add(key);
    }
    return seen.size === expectedByKey.size;
  };
  for (let index = 0; index < entries.length; index += 1) {
    const entry = entries[index];
    useBrowserClosePromptStore.setState({
      active: true,
      operationId,
      intent: "exit",
      entries,
      index,
      pending: null,
      error: null,
      returnFocus: captureReturnFocus(),
    });
    let decided = false;
    while (!decided) {
      const decision = await waitForDecision();
      if (!validate(index)) {
        closePrompt();
        return { status: "changed", decisions, discardIntents: [] };
      }
      if (decision === "cancel") {
        closePrompt();
        return { status: "cancelled", decisions, discardIntents: [] };
      }
      const current = useDocumentStore.getState().documents[entry.key];
      if (!current || !current.dirty || current.revision !== entry.editVersion) {
        closePrompt();
        return { status: "changed", decisions, discardIntents: [] };
      }
      if (decision === "save") {
        if (!entry.canSave || current.readOnly) {
          useBrowserClosePromptStore.setState({ pending: null, error: { kind: "readOnly" } });
          continue;
        }
        useBrowserClosePromptStore.setState({ pending: "save", error: null });
        try {
          await useDocumentStore.getState().save(current.path);
        } catch (error) {
          useBrowserClosePromptStore.setState({ pending: null, error: decisionError(current.path, error) });
          continue;
        }
        const after = useDocumentStore.getState().documents[entry.key];
        if (!after || after.dirty) {
          closePrompt();
          return { status: "changed", decisions, discardIntents: [] };
        }
        const saved = manifest.find((doc) => doc.key === entry.key);
        if (saved) {
          saved.editVersion = after.revision;
          saved.dirty = false;
        }
        for (const tabId of entry.tabIds) {
          decisions.push({ tabId, editVersion: entry.editVersion, decision: "saved" });
        }
      } else {
        useBrowserClosePromptStore.setState({ pending: null, error: null });
        discardIntents.push(makeDiscardIntent({
          path: current.path,
          editVersion: entry.editVersion,
          tabIds: entry.tabIds,
          operationId,
          intent: "exit",
        }));
        for (const tabId of entry.tabIds) {
          decisions.push({ tabId, editVersion: entry.editVersion, decision: "discarded" });
        }
      }
      decided = true;
    }
    if (!validate(index + 1)) {
      closePrompt();
      return { status: "changed", decisions, discardIntents: [] };
    }
  }
  closePrompt();
  return { status: "decided", decisions, discardIntents };
}

async function abortExitPreflight(operationId: string): Promise<void> {
  if (exitPendingDiscards?.batchId === operationId) exitPendingDiscards = null;
  resetExitMonitor();
  abortPendingPrompts();
  closePrompt();
  closeLeavePrompt();
  await broadcastExitStatus(operationId, "aborted");
  if (operationId) {
    try {
      await browserExitCancel(operationId);
    } catch {
      /* ignore: batch may already be gone */
    }
  }
}

/**
 * Apply discard choices chosen during exit once `exitApp` has committed, and
 * tell detached windows to do the same. Must only be called after the exit
 * actually commits; later exit-step cancellation calls `releaseBrowserExitGuard`.
 */
export async function finalizeBrowserExit(operationId: string | undefined): Promise<void> {
  if (!operationId || exitGuardHeld?.operationId !== operationId) return;
  thawExitEditors();
  dropBrowserExit();
  exitGuardHeld = null;
  finalizeBrowserExitDiscards(operationId);
  resetExitMonitor();
  await broadcastExitStatus(operationId, "finalized");
  endOperation();
}

/**
 * Release the exit preflight when a later exit step is cancelled. Guards are
 * released, pending prompts unwound and deferred discards dropped so every
 * window keeps its tabs, drafts and pages.
 */
export async function releaseBrowserExitGuard(operationId: string | undefined): Promise<void> {
  if (!operationId || exitGuardHeld?.operationId !== operationId) return;
  thawExitEditors();
  dropBrowserExit();
  exitGuardHeld = null;
  exitPendingDiscards = null;
  resetExitMonitor();
  abortPendingPrompts();
  closePrompt();
  closeLeavePrompt();
  await broadcastExitStatus(operationId, "aborted");
  try {
    await browserExitCancel(operationId);
  } catch {
    /* ignore: batch may already be released */
  }
  endOperation();
}

/**
 * Keep the child window's local approval bound to the frozen lease/pages and
 * document revisions. A new edit after approval aborts the batch instead of
 * letting finalized discards apply to an unseen revision.
 */
function stopChildApproval() {
  childApprovalWatcher?.();
  childApprovalWatcher = null;
}

function watchChildApproval(operationId: string): void {
  childApprovalWatcher?.();
  const frozenPages = buildExitPageManifest();
  const frozenWindow = frozenPages?.windowLabel;
  const docs = useDocumentStore.getState().documents;
  const paths = new Set(frozenPages?.entries.flatMap((tab) =>
    tab.localPath ? [documentPathKey(tab.localPath)] : []));
  const check = () => {
    if (childExitBatchId !== operationId) return;
    const current = useDocumentStore.getState().documents;
    const changed = !pagesStillValid(frozenPages) || [...paths].some((key) =>
      docs[key]?.revision !== current[key]?.revision || docs[key]?.dirty !== current[key]?.dirty);
    if (!changed) return;
    void browserExitCancel(operationId).catch(() => undefined);
    childApprovalWatcher?.();
    childApprovalWatcher = null;
    if (exitPendingDiscards?.batchId === operationId) exitPendingDiscards = null;
    if (childExitBatchId === operationId) { stopChildApproval(); childExitBatchId = null; }
    void broadcastExitStatus(
      operationId,
      "aborted",
      frozenWindow ?? "main",
      frozenWindow ?? "main",
    );
  };
  const unsubDoc = useDocumentStore.subscribe(check);
  const unsubBrowser = useBrowserStore.subscribe(check);
  childApprovalWatcher = () => {
    unsubDoc();
    unsubBrowser();
  };
}

/**
 * Detached-window side of an app-exit preflight. Core asks the window to
 * collect its own local document decisions and leave confirmations; commit
 * approves its part of the batch without merging or closing the window.
 */
export async function handleBrowserExitRequest(request: BrowserExitRequestEvent): Promise<void> {
  if (request.intent !== "exit") return;
  if (!request.operationId) return;
  if (!beginOperation("exit")) return;
  childExitBatchId = request.operationId;
  try {
    await ensureExitStatusListener();
    const outcome = await runCloseFlow("window", {
      intent: "exit",
      exitBatchId: request.operationId,
      armCommit: () => {
        watchChildApproval(request.operationId);
        return stopChildApproval;
      },
    });
    if (outcome.status !== "done" || childExitBatchId !== request.operationId) {
      stopChildApproval();
      if (exitPendingDiscards?.batchId === request.operationId) exitPendingDiscards = null;
      if (childExitBatchId === request.operationId) childExitBatchId = null;
      closePrompt();
      closeLeavePrompt();
    }
  } catch {
    stopChildApproval();
    if (exitPendingDiscards?.batchId === request.operationId) exitPendingDiscards = null;
    if (childExitBatchId === request.operationId) childExitBatchId = null;
    closePrompt();
    closeLeavePrompt();
  } finally {
    closePrompt();
    closeLeavePrompt();
    endOperation();
  }
}


/**
 * Main-window exit guard covering the main window, every detached window and
 * hidden groups (review S03). Each original window resolves its local
 * documents and leave confirmations; exit continues only when every window
 * accepted. Discards stay deferred until `finalizeBrowserExit`.
 */
export async function guardBrowserCloseBeforeExit(): Promise<boolean> {
  if (!beginOperation("exit")) return false;
  let keepOperation = false;
  try {
    await ensureExitStatusListener();
    for (let attempt = 0; attempt < MAX_RESTARTS; attempt += 1) {
      const pages = buildExitPageManifest();
      const documents = useDocumentStore.getState().documents;
      let prepared: CoreExitPrepareResult | null = null;
      const early: BrowserExitStatusEvent[] = [];
      try {
        collectingEarlyStatus = early;
        const result = await browserExitPrepare(collectExitMainDocs());
        if (!result.accepted) return false;
        prepared = (result.result as CoreExitPrepareResult | undefined) ?? null;
      } catch {
        restoreBrowserPageFocus();
        return false;
      }
      finally { collectingEarlyStatus = null; }
      if (!prepared?.operationId) return false;
      const exitWindows = prepared.exitWindows ?? [];
      setupExitMonitor(prepared.operationId, exitWindows.filter((w) => w.window !== "main" && w.status === "pending").map((w) => w.window));
      // Native children can reply before the prepare IPC resolves. Reapply only
      // the current Core operation; never synthesize an approval on timeout.
      for (const event of early) if (event.operationId === prepared.operationId) handleBrowserExitStatus(event);
      const leave = prepared.leave ?? [];
      const generic = needsGenericImpactWarning(prepared);
      let confirmedLeave = leave.map((item) => item.tabId);
      if (leave.length > 0 || generic) {
        const confirmed = await requestLeaveConfirmation({
          intent: "exit",
          leave,
          platformLeaveSupported: prepared.platformLeaveSupported,
          generic,
          reloadCount: 0,
        });
        if (!confirmed) {
          restoreBrowserPageFocus();
          await abortExitPreflight(prepared.operationId);
          return false;
        }
      }
      const manifest = buildExitDocManifest(prepared, documents);
      if (!pagesStillValid(pages) || !manifestStillValid(manifest)) {
        await abortExitPreflight(prepared.operationId);
        return false;
      }
      const entries = buildPromptEntries(prepared as unknown as CoreClosePrepareResult);
      const promptOperationId = nextOperationId();
      const outcome = await runExitDocDecisions(prepared, entries, promptOperationId, manifest);
      if (outcome.status !== "decided") {
        restoreBrowserPageFocus();
        await abortExitPreflight(prepared.operationId);
        if (outcome.status === "changed") continue;
        return false;
      }
      await waitForExitMonitor();
      if (exitMonitor?.aborted) {
        await abortExitPreflight(prepared.operationId);
        return false;
      }
      if (!manifestStillValid(manifest) || !pagesStillValid(pages)) {
        restoreBrowserPageFocus();
        await abortExitPreflight(prepared.operationId);
        continue;
      }
      let committed = false;
      for (let commitAttempt = 0; commitAttempt < COMMIT_ATTEMPTS; commitAttempt += 1) {
        let result;
        try {
          result = await browserExitCommit(prepared.operationId, outcome.decisions, confirmedLeave);
        } catch (error) {
          const detail = errorDetailOf(error);
          await abortExitPreflight(prepared.operationId);
          if (detail.includes("close-stale") && attempt < MAX_RESTARTS - 1) {
            // A tab/page changed after decisions were collected: start over so
            // the user re-confirms against the new frozen state.
            prepared = null;
            break;
          }
          return false;
        }
        if (!result.accepted) {
          await abortExitPreflight(prepared.operationId);
          return false;
        }
        const commit = result.result as CoreExitCommitResult | undefined;
        if (!commit) {
          await abortExitPreflight(prepared.operationId);
          return false;
        }
        if (commit.cancelled || commit.mode === "cancelled") {
          exitPendingDiscards = null;
          resetExitMonitor();
          return false;
        }
        if (commit.mode === "exit-pending" && commit.exitPending?.length) {
          if (exitMonitor) for (const window of commit.exitPending) {
            if (!exitMonitor.approved.has(window)) exitMonitor.pending.add(window);
          }
          await waitForExitMonitor();
          if (exitMonitor?.aborted) {
            await abortExitPreflight(prepared.operationId);
            return false;
          }
          if (!manifestStillValid(manifest) || !pagesStillValid(pages)) {
            restoreBrowserPageFocus();
            await abortExitPreflight(prepared.operationId);
            continue;
          }
          continue;
        }
        if (commit.blocked || commit.mode === "leave-required") {
          const nextLeave = await confirmCommitLeave(prepared, commit, "exit", confirmedLeave);
          if (!nextLeave.ok) {
            await abortExitPreflight(prepared.operationId);
            return false;
          }
          confirmedLeave = nextLeave.confirmedLeave;
          continue;
        }
        if (commit.mode === "confirmed") {
          committed = true;
          break;
        }
        await abortExitPreflight(prepared.operationId);
        return false;
      }
      if (!committed) {
        if (!prepared) continue;
        await abortExitPreflight(prepared!.operationId);
        return false;
      }
      const ready = prepared!;
      if (!exitMonitor || exitMonitor.operationId !== ready.operationId || exitMonitor.aborted || !pagesStillValid(pages)) {
        await abortExitPreflight(ready.operationId);
        return false;
      }
      if (outcome.discardIntents.length > 0) queueExitDiscardIntents(ready.operationId, outcome.discardIntents);
      if (!manifestStillValid(manifest) || !pagesStillValid(pages)) {
        restoreBrowserPageFocus();
        await abortExitPreflight(ready.operationId);
        continue;
      }
      exitGuardHeld = {
        operationId: ready.operationId,
        manifest,
        pages,
        aborted: false,
      };
      holdBrowserExit(ready.operationId, outcome.discardIntents);
      resetExitMonitor();
      keepOperation = true;
      return true;
    }
    return false;
  } catch (error) {
    closePrompt();
    closeLeavePrompt();
    resetExitMonitor();
    return false;
  } finally {
    closePrompt();
    closeLeavePrompt();
    if (!keepOperation) endOperation();
  }
}
