/**
 * Shared Core two-phase close/transfer protocol types and helpers (review
 * R02/R05). Wire shapes mirror `src-tauri/src/browser/close_guard.rs`.
 */
import {
  browserApply,
  nextBrowserRequestId,
  toBrowserError,
  type BrowserAction,
  type BrowserApplyResult,
  type BrowserSnapshot,
  type BrowserTab,
} from "../ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";

export type BrowserCloseKind = "close" | "closeOthers" | "closeRight" | "closeAll";
export type CoreCloseKind = "tab" | "others" | "right" | "all" | "window";
export type OperationKind = "close" | "transfer" | "exit";
/** Explicit tri-state leave verification result reported by Core (review S02). */
export type LeaveProbeState = "allowed" | "needs-confirm" | "unknown";

export const MAX_RESTARTS = 5;
export const COMMIT_ATTEMPTS = 3;

export function orderedTabs(snapshot: BrowserSnapshot): BrowserTab[] {
  return [...snapshot.group.tabs].sort((a, b) => a.order - b.order);
}

let operationCounter = 0;
let operationInFlight: OperationKind | null = null;

export function nextOperationId(): number {
  operationCounter += 1;
  return operationCounter;
}

export function beginOperation(kind: OperationKind): boolean {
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

import type { LocalDocSnapshot } from "../ipc/browser";

export interface CoreLocalItem {
  tabId: string;
  kind: "web" | "local";
  title: string;
  pinned: boolean;
  order: number;
  navId: number;
  phase: string;
  local?: {
    path: string;
    name: string;
    readOnlyReason?: string | null;
    documentGeneration: number;
    needsOpen: boolean;
    source: string;
    allowNetwork: boolean;
    hasPreview: boolean;
  };
  /** Web tab that currently holds a loaded page (not blank/deferred/crashed). */
  loaded?: boolean;
  doc?: { path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean };
}

export interface CoreLeaveItem {
  tabId: string;
  source: string;
}

export interface CoreCloseDirty {
  tabId: string;
  path: string;
  editVersion: number;
  readOnly: boolean;
  canSave: boolean;
}

export interface CoreClosePrepareResult {
  operationId: string;
  kind: CoreCloseKind;
  target: "close" | "window";
  ownerWindow: string;
  groupId: string;
  revision: number;
  tabIds: string[];
  items: CoreLocalItem[];
  dirty: CoreCloseDirty[];
  leave: CoreLeaveItem[];
  platformLeaveSupported: boolean;
  leaveState?: LeaveProbeState;
  destructive: boolean;
  /** Part of an app-exit batch: commit confirms/approves without closing. */
  exitBatch?: boolean;
  /** Batch id shared by every window participating in an app exit. */
  exitBatchId?: string;
}

export interface CoreCloseCommitResult {
  operationId: string;
  cancelled: boolean;
  blocked: boolean;
  mode: "closed" | "cancelled" | "leave-required" | "merge" | "confirmed";
  closedTabs: string[];
  activeTabId: string | null;
  merged: boolean;
  closing: boolean;
  transferId?: string;
  leave?: CoreLeaveItem[];
  platformLeaveSupported?: boolean;
  leaveState?: LeaveProbeState;
}

export interface BrowserTransferPrepareResult {
  transferId: string;
  operationId: string;
  targetWindow: string;
  targetGroupId: string;
  target: "detached" | "main";
  tabIds: string[];
  items: CoreLocalItem[];
  dirty: CoreCloseDirty[];
  requiresReloadConfirm: boolean;
  reloadTabIds: string[];
  stayTabIds: string[];
  leave: CoreLeaveItem[];
  platformLeaveSupported: boolean;
  leaveState?: LeaveProbeState;
  destructive: boolean;
  committed?: boolean;
  movedTabIds?: string[];
}

export interface CoreTransferConfirmResult {
  transferId: string;
  confirmed: boolean;
  blocked: boolean;
  leave?: CoreLeaveItem[];
  platformLeaveSupported?: boolean;
  leaveState?: LeaveProbeState;
  committed?: boolean;
  already?: boolean;
}

export interface ExpectedDirty {
  tabId: string;
  key: string;
  editVersion: number;
  conflict: boolean;
}

/** Per-window entry in an app-exit preflight response (S03). */
export interface CoreExitWindow {
  window: string;
  groupId: string;
  hasLease: boolean;
  status: "pending" | "approved" | "cancelled" | "failed";
  tabIds: string[];
  localTabs: { tabId: string; path: string; name: string }[];
}

export interface CoreExitPrepareResult {
  operationId: string;
  kind: "window";
  target: "window";
  ownerWindow: string;
  groupId: string;
  revision: number;
  tabIds: string[];
  items: CoreLocalItem[];
  dirty: CoreCloseDirty[];
  leave: CoreLeaveItem[];
  platformLeaveSupported: boolean;
  leaveState?: LeaveProbeState;
  destructive: boolean;
  exitBatch?: boolean;
  exitWindows?: CoreExitWindow[];
}

export interface CoreExitCommitResult {
  operationId: string;
  cancelled: boolean;
  blocked: boolean;
  mode: "closed" | "cancelled" | "leave-required" | "merge" | "confirmed" | "exit-pending";
  closedTabs: string[];
  activeTabId: string | null;
  merged: boolean;
  closing: boolean;
  exitPending?: string[];
  leave?: CoreLeaveItem[];
  platformLeaveSupported?: boolean;
  leaveState?: LeaveProbeState;
  exitBatch?: boolean;
}

export interface BrowserCloseResult {
  handled: boolean;
  closed: boolean;
  requestedTabIds: string[];
  reason: "done" | "cancelled" | "failed" | "noop" | "busy" | "unavailable" | "changed";
  mode?: "closed" | "merge" | "confirmed";
}

export interface BrowserWindowCloseResult {
  approved: boolean;
  reason: BrowserCloseResult["reason"];
  mode?: "closed" | "merge" | "confirmed";
}

export interface BrowserTransferPreflightResult {
  ok: boolean;
  reason: "ready" | "cancelled" | "failed" | "busy" | "unavailable" | "changed";
  tabIds: string[];
  baseRevision: number;
  leaseId: string | null;
  epoch: number;
  groupId?: string | null;
  windowLabel?: string;
  discardIntents?: import("./closeDiscard").DiscardIntent[];
  docs: LocalDocSnapshot[];
}

export interface BrowserTransferConfirmResult {
  ok: boolean;
  reason: "confirmed" | "cancelled" | "failed" | "busy" | "unavailable";
  committed?: boolean;
}

export async function sendBrowserAction(action: BrowserAction, options: { baseRevision?: number } = {}): Promise<BrowserApplyResult> {
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.leaseId) {
    throw { code: "UNAVAILABLE", retryable: true, detailId: "lease" };
  }
  return browserApply({
    leaseId: state.leaseId,
    epoch: state.epoch,
    requestId: nextBrowserRequestId("browser-coordinator"),
    baseRevision: options.baseRevision ?? state.revision,
    action,
  });
}

export async function sendCloseCancel(operationId: string): Promise<void> {
  if (!operationId) return;
  try {
    await sendBrowserAction({ type: "close.cancel", operationId });
  } catch {
    // Guard already gone or lease released; cancel is best effort and idempotent.
  }
}

export function errorDetailOf(error: unknown): string {
  const browserError = toBrowserError(error);
  return browserError.detailId ?? browserError.message ?? "";
}
