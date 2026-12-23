/**
 * Prompt stores and submission helpers shared by the close and transfer
 * coordinators (review R02/R05). Kept separate so dialogs can drive both
 * flows without importing the transaction code.
 */
import { create } from "zustand";
import type { BrowserNetworkMode } from "../ipc/browser";
import { documentPathKey } from "../openFile/pathIdentity";
import { useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";

export type BrowserCloseIntent = "close" | "transfer" | "exit";
/** Leave-impact prompt contexts; `"switch"` is a destructive proxy/route rebuild (S04). */
export type BrowserLeaveIntent = BrowserCloseIntent | "switch";

export interface DirtyBrowserDocument {
  /** Primary tab; `tabIds` holds every frozen dirty tab sharing this path. */
  tabId: string;
  tabIds: string[];
  path: string;
  key: string;
  name: string;
  /** Core-frozen edit version used in commit decisions. */
  editVersion: number;
  readOnly: boolean;
  canSave: boolean;
  readOnlyReason?: string;
  conflict: boolean;
  source: string;
}

export type BrowserClosePromptErrorKind = "conflict" | "save" | "readOnly" | "unavailable";

export interface BrowserClosePromptError {
  kind: BrowserClosePromptErrorKind;
  detail?: string;
}

export interface BrowserClosePromptState {
  active: boolean;
  operationId: number;
  intent: BrowserCloseIntent;
  entries: DirtyBrowserDocument[];
  index: number;
  pending: "save" | "discard" | "cancel" | null;
  error: BrowserClosePromptError | null;
  returnFocus: HTMLElement | null;
}

export interface BrowserLeavePromptRequest {
  intent: BrowserLeaveIntent;
  leave: { tabId: string; source: string }[];
  platformLeaveSupported: boolean;
  /**
   * Show the conservative form-input impact warning: the platform/engine
   * could not verify leave state for these loaded pages (S02).
   */
  generic: boolean;
  reloadCount: number;
  /** Only a requested mode, never a route key, address or credential. */
  destinationMode?: BrowserNetworkMode;
}

export interface BrowserLeavePromptState {
  /** UI-only sequence, not a backend authorization or operation token. */
  presentation: number;
  active: boolean;
  request: BrowserLeavePromptRequest | null;
}


const initialPromptState: BrowserClosePromptState = {
  active: false,
  operationId: 0,
  intent: "close",
  entries: [],
  index: 0,
  pending: null,
  error: null,
  returnFocus: null,
};

let leavePresentation = 0;
const initialLeaveState: BrowserLeavePromptState = { presentation: 0, active: false, request: null };

export const useBrowserClosePromptStore = create<BrowserClosePromptState>(() => ({ ...initialPromptState }));
export const useBrowserLeavePromptStore = create<BrowserLeavePromptState>(() => ({ ...initialLeaveState }));

export function captureReturnFocus(): HTMLElement | null {
  if (typeof document === "undefined") return null;
  const active = document.activeElement;
  return active instanceof HTMLElement && active !== document.body ? active : null;
}

let decisionResolve: ((decision: "save" | "discard" | "cancel") => void) | null = null;
let leaveResolve: ((confirmed: boolean) => void) | null = null;

function chattyError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error && typeof (error as { message?: unknown }).message === "string") {
    return (error as { message: string }).message;
  }
  if (error && typeof error === "object" && "detailId" in error && typeof (error as { detailId?: unknown }).detailId === "string") {
    return (error as { detailId: string }).detailId;
  }
  return String(error);
}

export function decisionError(path: string, error: unknown, conflictHint = false): BrowserClosePromptError {
  const detail = chattyError(error);
  const document = useDocumentStore.getState().documents[documentPathKey(path)];
  const conflict = conflictHint || Boolean(document?.external) || /conflict|hash_mismatch/i.test(detail);
  return { kind: conflict ? "conflict" : "save", detail };
}

export function closePrompt(): void {
  decisionResolve = null;
  useBrowserClosePromptStore.setState({ ...initialPromptState });
}

/**
 * Abort all pending close/leave prompts (app-exit batch aborted by another
 * window or by a later exit step). Resolves them as cancel/deny so every
 * coordinator unwinds without discarding drafts.
 */
export function abortPendingPrompts(): void {
  const decision = decisionResolve;
  const leave = leaveResolve;
  decisionResolve = null;
  leaveResolve = null;
  closePrompt();
  closeLeavePrompt();
  if (decision) decision("cancel");
  if (leave) leave(false);
}

export function closeLeavePrompt(): void {
  leaveResolve = null;
  useBrowserLeavePromptStore.setState({ ...initialLeaveState });
}

export function waitForDecision(): Promise<"save" | "discard" | "cancel"> {
  return new Promise((resolve) => {
    decisionResolve = resolve;
  });
}

export function requestLeaveConfirmation(request: BrowserLeavePromptRequest): Promise<boolean> {
  // An overlapping operation cannot replace an already visible decision or
  // consume that other operation's result. Its caller must explicitly retry.
  if ((leaveResolve && useBrowserLeavePromptStore.getState().active) || leavePresentation >= Number.MAX_SAFE_INTEGER) return Promise.resolve(false);
  return new Promise((resolve) => {
    leaveResolve = resolve;
    useBrowserLeavePromptStore.setState({ active: true, request, presentation: ++leavePresentation });
  });
}

/** Cancellation belongs to the exact requester, not merely the same intent. */
export function cancelOwnedLeaveConfirmation(request: BrowserLeavePromptRequest): void {
  if (useBrowserLeavePromptStore.getState().request === request) submitBrowserLeaveDecision(false);
}

/** Resolve the currently displayed close-document decision. */
export function submitBrowserCloseDecision(decision: "save" | "discard" | "cancel"): void {
  const state = useBrowserClosePromptStore.getState();
  if (!state.active || !decisionResolve || state.pending) return;
  if (decision !== "cancel") {
    const entry = state.entries[state.index];
    if (decision === "save" && entry && !entry.canSave) {
      useBrowserClosePromptStore.setState({ error: { kind: "readOnly" } });
      return;
    }
    useBrowserClosePromptStore.setState({ pending: decision, error: null });
  } else if (state.intent === "close") {
    useBrowserClosePromptStore.setState({ pending: "cancel", error: null });
  }
  const resolve = decisionResolve;
  decisionResolve = null;
  resolve(decision);
}

/** Resolve the currently displayed leave/reload confirmation. */
export function submitBrowserLeaveDecision(confirmed: boolean, original?: BrowserLeavePromptRequest): void {
  if (original && useBrowserLeavePromptStore.getState().request !== original) return;
  if (!useBrowserLeavePromptStore.getState().active || !leaveResolve) return;
  const resolve = leaveResolve;
  leaveResolve = null;
  closeLeavePrompt();
  resolve(confirmed);
}


/**
 * Best-effort return of GTK focus to the active native web page after a
 * cancelled close/leave prompt (review S02). Without this the shell retained
 * focus and typing/IME input did not reach the page's form field.
 */
export function restoreBrowserPageFocus(): void {
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.snapshot) return;
  const active = state.snapshot.group.tabs.find((tab) => tab.id === state.snapshot?.group.activeTabId);
  if (!active || active.kind !== "web") return;
  void state.applyBrowserAction({ type: "focus", target: "page", tabId: active.id }).catch(() => undefined);
}
