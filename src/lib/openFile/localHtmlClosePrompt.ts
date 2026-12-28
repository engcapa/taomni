/** Window-local save, discard and cancel decisions shared by preview owners.
 * The calling operation owns validation and the final discard transaction.
 */
import { create } from "zustand";
import { documentPathKey } from "./pathIdentity";
import { useDocumentStore } from "../../stores/documentStore";

export type HtmlCloseIntent = "close" | "transfer" | "exit";
export interface DirtyHtmlDocument {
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

export type HtmlClosePromptErrorKind = "conflict" | "save" | "readOnly" | "unavailable";

export interface HtmlClosePromptError {
  kind: HtmlClosePromptErrorKind;
  detail?: string;
}

export interface HtmlClosePromptState {
  active: boolean;
  operationId: number;
  intent: HtmlCloseIntent;
  entries: DirtyHtmlDocument[];
  index: number;
  pending: "save" | "discard" | "cancel" | null;
  error: HtmlClosePromptError | null;
  returnFocus: HTMLElement | null;
}

const initialPromptState: HtmlClosePromptState = {
  active: false,
  operationId: 0,
  intent: "close",
  entries: [],
  index: 0,
  pending: null,
  error: null,
  returnFocus: null,
};

export const useHtmlClosePromptStore = create<HtmlClosePromptState>(() => ({ ...initialPromptState }));

export function captureReturnFocus(): HTMLElement | null {
  if (typeof document === "undefined") return null;
  const active = document.activeElement;
  return active instanceof HTMLElement && active !== document.body ? active : null;
}

let decisionResolve: ((decision: "save" | "discard" | "cancel") => void) | null = null;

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

export function decisionError(path: string, error: unknown, conflictHint = false): HtmlClosePromptError {
  const detail = chattyError(error);
  const document = useDocumentStore.getState().documents[documentPathKey(path)];
  const conflict = conflictHint || Boolean(document?.external) || /conflict|hash_mismatch/i.test(detail);
  return { kind: conflict ? "conflict" : "save", detail };
}

export function closePrompt(): void {
  decisionResolve = null;
  useHtmlClosePromptStore.setState({ ...initialPromptState });
}

export function abortHtmlPrompt(): void {
  const decision = decisionResolve;
  closePrompt();
  decision?.("cancel");
}

export function waitForDecision(): Promise<"save" | "discard" | "cancel"> {
  return new Promise((resolve) => {
    decisionResolve = resolve;
  });
}

/** Resolve the currently displayed close-document decision. */
export function submitHtmlCloseDecision(decision: "save" | "discard" | "cancel"): void {
  const state = useHtmlClosePromptStore.getState();
  if (!state.active || !decisionResolve || state.pending) return;
  if (decision !== "cancel") {
    const entry = state.entries[state.index];
    if (decision === "save" && entry && !entry.canSave) {
      useHtmlClosePromptStore.setState({ error: { kind: "readOnly" } });
      return;
    }
    useHtmlClosePromptStore.setState({ pending: decision, error: null });
  } else if (state.intent === "close") {
    useHtmlClosePromptStore.setState({ pending: "cancel", error: null });
  }
  const resolve = decisionResolve;
  decisionResolve = null;
  resolve(decision);
}

let operationCounter = 0;
let operationInFlight: HtmlCloseIntent | null = null;

export function nextOperationId(): number {
  operationCounter += 1;
  return operationCounter;
}

export function beginOperation(kind: HtmlCloseIntent): boolean {
  if (operationInFlight) return false;
  operationInFlight = kind;
  return true;
}

export function endOperation(): void {
  operationInFlight = null;
}

export function resetOperationStateForTests(): void {
  operationCounter = 0;
  operationInFlight = null;
}
