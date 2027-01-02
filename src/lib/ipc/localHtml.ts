import { invoke } from "@tauri-apps/api/core";
import type { LocalHtmlOpenSource } from "../openFile/localHtml";

export interface LocalHtmlLease {
  readonly label: string;
  readonly instance: string;
}

export interface LocalHtmlSelection {
  path: string;
  source: LocalHtmlOpenSource;
  requestId: string;
  readOnlyReason?: string;
}

export interface LocalHtmlGrant {
  grantId: string;
  path: string;
  name: string;
  source: LocalHtmlOpenSource;
  readOnlyReason?: string;
  ownerWindow: string;
  expiresAt: number;
  identityKey: string;
}

export interface LocalHtmlVersion {
  readonly id: string;
  readonly generation: number;
}

/** Private to the owning WebView. Only a document reference may leave it. */
export interface LocalHtmlReference extends LocalHtmlVersion {
  readonly path: string;
  readonly name: string;
  readonly source: LocalHtmlOpenSource;
  readonly readOnlyReason: string | null;
}

export interface LocalHtmlPreview extends LocalHtmlReference {
  readonly allowScripts: boolean;
  // Older offline receipts omit these two fields. They can never grant a
  // network connection or expand a temporary file into a directory.
  readonly allowNetwork?: boolean;
  readonly allowResources?: boolean;
  readonly url: string;
  readonly token: string;
}

export interface LocalHtmlGroup {
  readonly activeId: string;
  readonly documents: readonly LocalHtmlReference[];
}

export type LocalHtmlReceipt =
  | { kind: "opened" | "reused"; preview: LocalHtmlPreview }
  | { kind: "elsewhere"; documentId: string; owner: string };

/** Only a checked reuse operation can report that the file has no owner. */
export type UnownedLocalHtml = { kind: "unowned" };

export interface LocalHtmlTransport {
  attach(): Promise<LocalHtmlLease>;
  grant(lease: LocalHtmlLease, file: LocalHtmlSelection): Promise<LocalHtmlGrant>;
  open(lease: LocalHtmlLease, grantId: string, requestId: string, target?: "existing"):
    Promise<LocalHtmlReceipt | UnownedLocalHtml>;
  focus(lease: LocalHtmlLease, grantId: string, requestId: string): Promise<LocalHtmlVersion>;
  cancelFocus(lease: LocalHtmlLease, grantId: string, requestId: string): Promise<void>;
  acceptFocus(lease: LocalHtmlLease, notice: string): Promise<LocalHtmlPreview>;
  detach(lease: LocalHtmlLease, documents: readonly LocalHtmlVersion[], activeId: string): Promise<void>;
  receiveDetach(lease: LocalHtmlLease): Promise<LocalHtmlGroup>;
  returnToMain(lease: LocalHtmlLease, documents: readonly LocalHtmlVersion[], activeId: string): Promise<void>;
  acceptReturn(lease: LocalHtmlLease, notice: string): Promise<LocalHtmlGroup>;
  declineReturn(lease: LocalHtmlLease, notice: string): Promise<void>;
  pending(lease: LocalHtmlLease): Promise<LocalHtmlReference[]>;
  reopen(lease: LocalHtmlLease, version: LocalHtmlVersion & { source?: LocalHtmlOpenSource }, requestId: string): Promise<LocalHtmlPreview>;
  snapshot(lease: LocalHtmlLease): Promise<LocalHtmlPreview[]>;
  reload(lease: LocalHtmlLease, version: LocalHtmlVersion): Promise<LocalHtmlPreview>;
  close(lease: LocalHtmlLease, version: LocalHtmlVersion): Promise<void>;
  closeMany(lease: LocalHtmlLease, documents: readonly LocalHtmlVersion[]): Promise<void>;
  revoke(grantId: string): Promise<void>;
}

/** The caller may return an unused grant but cannot select another window. */
export function cancelLocalHtmlGrant(grantId: string): Promise<void> {
  return invoke<void>("viewer_local_html_cancel_grant", { grantId });
}

// Build each request explicitly. A selected file can carry UI metadata, but
// neither it nor a snapshot can supply a native label, policy, URL or token.
export const localHtmlTransport: LocalHtmlTransport = {
  attach: () => invoke("viewer_local_html", { request: { op: "attach" } }),
  grant({ instance }, { path, source, requestId, readOnlyReason }) {
    if (source === "mail-attachment") {
      const language = document.documentElement.lang.toLowerCase().startsWith("zh") ? "zh" : "en";
      return invoke("viewer_local_html", { request: { op: "reviewMail", instance, path, requestId, language } });
    }
    return invoke("viewer_local_html", {
      request: {
        op: "grant", instance, path, source, requestId,
        ...(readOnlyReason === undefined ? {} : { readOnlyReason }),
      },
    });
  },
  open: ({ instance }, grantId, requestId, target) =>
    invoke("viewer_local_html", { request: { op: target === "existing" ? "reuse" : "open", instance, grantId, requestId } }),
  focus: ({ instance }, grantId, requestId) =>
    invoke("viewer_local_html", { request: { op: "focus", instance, grantId, requestId } }),
  cancelFocus: ({ instance }, grantId, requestId) =>
    invoke("viewer_local_html", { request: { op: "cancelFocus", instance, grantId, requestId } }),
  acceptFocus: ({ instance }, notice) =>
    invoke("viewer_local_html", { request: { op: "acceptFocus", instance, notice } }),
  detach: ({ instance }, documents, activeId) =>
    invoke("viewer_local_html", { request: {
      op: "detach", instance, activeId, documents: documents.map(({ id, generation }) => ({ id, generation })),
    } }),
  receiveDetach: ({ instance }) => invoke("viewer_local_html", { request: { op: "receiveDetach", instance } }),
  returnToMain: ({ instance }, documents, activeId) =>
    invoke("viewer_local_html", { request: {
      op: "returnToMain", instance, activeId, documents: documents.map(({ id, generation }) => ({ id, generation })),
    } }),
  declineReturn: ({ instance }, notice) =>
    invoke("viewer_local_html", { request: { op: "declineReturn", instance, notice } }),
  acceptReturn: ({ instance }, notice) =>
    invoke("viewer_local_html", { request: { op: "acceptReturn", instance, notice } }),
  pending: ({ instance }) => invoke("viewer_local_html", { request: { op: "pending", instance } }),
  reopen: ({ instance }, { id, generation, source }, requestId) => source === "mail-attachment"
    ? invoke("viewer_local_html", { request: { op: "reopenMail", instance, id, generation } })
    : invoke("viewer_local_html", { request: { op: "reopen", instance, id, generation, requestId } }),
  snapshot: ({ instance }) => invoke("viewer_local_html", { request: { op: "snapshot", instance } }),
  reload: ({ instance }, { id, generation }) =>
    invoke("viewer_local_html", { request: { op: "reload", instance, id, generation } }),
  close: ({ instance }, { id, generation }) =>
    invoke("viewer_local_html", { request: { op: "close", instance, id, generation } }),
  closeMany: ({ instance }, documents) =>
    invoke("viewer_local_html", { request: {
      op: "closeMany", instance, documents: documents.map(({ id, generation }) => ({ id, generation })),
    } }),
  revoke: cancelLocalHtmlGrant,
};
