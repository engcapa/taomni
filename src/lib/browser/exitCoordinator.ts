/**
 * Application-exit preflight coordinator (review S03; extracted from
 * closeCoordinator.ts). Core freezes the main window, every detached window and
 * hidden groups; each original window resolves its local documents and leave
 * confirmations; exit commits only after every window accepts. Deferred
 * discards are applied only after `exitApp` commits.
 */
import { documentPathKey } from "../openFile/pathIdentity";
import {
  browserExitCancel,
  browserExitCommit,
  browserExitPrepare,
  listenBrowserExitStatus,
  type BrowserExitRequestEvent,
  type BrowserExitStatusEvent,
  type LocalDocDecision,
  type LocalDocSnapshot,
} from "../ipc/browser";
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
  type CoreExitWindow,
} from "./closeProtocol";
import { collectLocalDocSnapshots } from "./closeResources";
import {
  buildPromptEntries,
  confirmCommitLeave,
  needsGenericImpactWarning,
  runCloseFlow,
} from "./closeCoordinator";

let exitPendingDiscards: DiscardIntent[] = [];
interface ExitMonitorState {
  operationId: string;
  pending: Set<string>;
  aborted: boolean;
  reason: string | null;
  waiters: Set<() => void>;
}
let exitGuardHeld: { operationId: string; windows: CoreExitWindow[] } | null = null;
let exitMonitor: ExitMonitorState | null = null;
let exitStatusListener: Promise<void> | null = null;
const EXIT_WAIT_TIMEOUT_MS = 120_000;

/** Record discard intents chosen during exit; released only after exit commits. */
export function queueExitDiscardIntents(intents: readonly DiscardIntent[]): void {
  exitPendingDiscards = [...intents];
}

/** Test hook: drop pending prompts/monitor state for an exit batch. */
export function resetExitCoordinatorForTests(): void {
  exitPendingDiscards = [];
  exitGuardHeld = null;
  exitMonitor = null;
  exitStatusListener = null;
}

export function finalizeBrowserExitDiscards(): void {
  const intents = exitPendingDiscards;
  exitPendingDiscards = [];
  if (intents.length > 0) applyDiscardIntents(intents, { remainingKeys: new Set() });
}

/** Drop exit discard intents when a later exit step is cancelled. */
export function cancelBrowserExitDiscards(): void {
  exitPendingDiscards = [];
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
  if (event.status === "finalized") {
    finalizeBrowserExitDiscards();
    return;
  }
  if (event.status === "aborted" && event.sourceWindow === "main") {
    abortPendingPrompts();
    closePrompt();
    closeLeavePrompt();
    cancelBrowserExitDiscards();
    resetExitMonitor();
    return;
  }
  const monitor = exitMonitor;
  if (monitor && (!event.operationId || event.operationId === monitor.operationId)) {
    if (event.status === "approved") {
      monitor.pending.delete(event.sourceWindow);
    } else {
      monitor.aborted = true;
      monitor.reason = event.reason ?? event.status;
      monitor.pending.clear();
    }
    notifyExitMonitor();
  }
  // A detached window whose prompt is still open is told to unwind when
  // another window cancels/fails the exit batch.
  if (
    event.sourceWindow !== event.window
    && (event.status === "cancelled" || event.status === "failed" || event.status === "aborted")
  ) {
    abortPendingPrompts();
    closePrompt();
    closeLeavePrompt();
    cancelBrowserExitDiscards();
  }
}

async function broadcastExitStatus(
  operationId: string,
  status: "aborted" | "finalized",
): Promise<void> {
  try {
    const { emit } = await import("@tauri-apps/api/event");
    await emit("browser://exit-status", {
      operationId,
      window: "main",
      sourceWindow: "main",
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
  if (state.status === "ready" && state.snapshot) {
    return collectLocalDocSnapshots(orderedTabs(state.snapshot).map((tab) => tab.id), state.snapshot);
  }
  // Main is on Explorer / browser surface released: send every dirty document
  // it still holds without tab ids; Core matches by canonical path against the
  // hidden main group.
  return Object.values(useDocumentStore.getState().documents)
    .filter((document) => document.dirty)
    .map((document) => ({
      tabId: "",
      path: document.path,
      editVersion: document.revision,
      dirty: true,
      readOnly: document.readOnly,
      decision: "none" as const,
    }));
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
  exitPendingDiscards = [];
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
export async function finalizeBrowserExit(): Promise<void> {
  const held = exitGuardHeld;
  exitGuardHeld = null;
  finalizeBrowserExitDiscards();
  resetExitMonitor();
  await broadcastExitStatus(held?.operationId ?? "", "finalized");
  endOperation();
}

/**
 * Release the exit preflight when a later exit step is cancelled. Guards are
 * released, pending prompts unwound and deferred discards dropped so every
 * window keeps its tabs, drafts and pages.
 */
export async function releaseBrowserExitGuard(): Promise<void> {
  const held = exitGuardHeld;
  exitGuardHeld = null;
  exitPendingDiscards = [];
  resetExitMonitor();
  abortPendingPrompts();
  closePrompt();
  closeLeavePrompt();
  await broadcastExitStatus(held?.operationId ?? "", "aborted");
  if (held?.operationId) {
    try {
      await browserExitCancel(held.operationId);
    } catch {
      /* ignore: batch may already be released */
    }
  }
  endOperation();
}

/**
 * Detached-window side of an app-exit preflight. Core asks the window to
 * collect its own local document decisions and leave confirmations; commit
 * approves its part of the batch without merging or closing the window.
 */
export async function handleBrowserExitRequest(request: BrowserExitRequestEvent): Promise<void> {
  if (request.intent !== "exit") return;
  if (!beginOperation("exit")) return;
  try {
    await ensureExitStatusListener();
    const outcome = await runCloseFlow("window", { intent: "exit" });
    if (outcome.status !== "done") {
      exitPendingDiscards = [];
      closePrompt();
      closeLeavePrompt();
    }
  } catch {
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
      let prepared: CoreExitPrepareResult | null = null;
      try {
        const result = await browserExitPrepare(collectExitMainDocs());
        if (!result.accepted) return false;
        prepared = (result.result as CoreExitPrepareResult | undefined) ?? null;
      } catch {
        restoreBrowserPageFocus();
        return false;
      }
      if (!prepared?.operationId) return false;
      const exitWindows = prepared.exitWindows ?? [];
      setupExitMonitor(
        prepared.operationId,
        exitWindows.filter((entry) => entry.window !== "main" && entry.status === "pending").map((entry) => entry.window),
      );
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
      const entries = buildPromptEntries(prepared as unknown as CoreClosePrepareResult);
      const promptOperationId = nextOperationId();
      const outcome = await runExitDocDecisions(prepared, entries, promptOperationId);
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
          exitPendingDiscards = [];
          resetExitMonitor();
          return false;
        }
        if (commit.mode === "exit-pending" && commit.exitPending?.length) {
          if (exitMonitor) for (const window of commit.exitPending) exitMonitor.pending.add(window);
          await waitForExitMonitor();
          if (exitMonitor?.aborted) {
            await abortExitPreflight(prepared.operationId);
            return false;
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
      exitPendingDiscards = outcome.discardIntents;
      exitGuardHeld = { operationId: ready.operationId, windows: exitWindows };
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
