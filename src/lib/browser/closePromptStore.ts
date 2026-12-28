/** Legacy page-leave prompts. Local document decisions belong to Core. */
import { create } from "zustand";
import type { BrowserNetworkMode } from "../ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";
import { abortHtmlPrompt, type HtmlCloseIntent } from "../openFile/localHtmlClosePrompt";

export {
  captureReturnFocus, closePrompt, decisionError, waitForDecision,
  useHtmlClosePromptStore as useBrowserClosePromptStore,
  submitHtmlCloseDecision as submitBrowserCloseDecision,
  type HtmlCloseIntent as BrowserCloseIntent,
  type DirtyHtmlDocument as DirtyBrowserDocument,
  type HtmlClosePromptErrorKind as BrowserClosePromptErrorKind,
  type HtmlClosePromptError as BrowserClosePromptError,
  type HtmlClosePromptState as BrowserClosePromptState,
} from "../openFile/localHtmlClosePrompt";

export type BrowserLeaveIntent = HtmlCloseIntent | "switch";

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

let leavePresentation = 0;
const initialLeaveState: BrowserLeavePromptState = { presentation: 0, active: false, request: null };

export const useBrowserLeavePromptStore = create<BrowserLeavePromptState>(() => ({ ...initialLeaveState }));

let leaveResolve: ((confirmed: boolean) => void) | null = null;

export function abortPendingPrompts(): void {
  const leave = leaveResolve;
  abortHtmlPrompt();
  closeLeavePrompt();
  leave?.(false);
}

export function closeLeavePrompt(): void {
  leaveResolve = null;
  useBrowserLeavePromptStore.setState({ ...initialLeaveState });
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
