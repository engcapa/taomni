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
export interface LocalHtmlPreview extends LocalHtmlVersion {
  readonly path: string;
  readonly name: string;
  readonly source: LocalHtmlOpenSource;
  readonly readOnlyReason: string | null;
  readonly allowScripts: boolean;
  readonly url: string;
  readonly token: string;
}

export type LocalHtmlReceipt =
  | { kind: "opened" | "reused"; preview: LocalHtmlPreview }
  | { kind: "elsewhere"; documentId: string; owner: string };

export interface LocalHtmlTransport {
  attach(): Promise<LocalHtmlLease>;
  grant(lease: LocalHtmlLease, file: LocalHtmlSelection): Promise<LocalHtmlGrant>;
  open(lease: LocalHtmlLease, grantId: string, requestId: string): Promise<LocalHtmlReceipt>;
  snapshot(lease: LocalHtmlLease): Promise<LocalHtmlPreview[]>;
  reload(lease: LocalHtmlLease, version: LocalHtmlVersion): Promise<LocalHtmlPreview>;
  close(lease: LocalHtmlLease, version: LocalHtmlVersion): Promise<void>;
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
    return invoke("viewer_local_html", {
      request: {
        op: "grant", instance, path, source, requestId,
        ...(readOnlyReason === undefined ? {} : { readOnlyReason }),
      },
    });
  },
  open: ({ instance }, grantId, requestId) =>
    invoke("viewer_local_html", { request: { op: "open", instance, grantId, requestId } }),
  snapshot: ({ instance }) => invoke("viewer_local_html", { request: { op: "snapshot", instance } }),
  reload: ({ instance }, { id, generation }) =>
    invoke("viewer_local_html", { request: { op: "reload", instance, id, generation } }),
  close: ({ instance }, { id, generation }) =>
    invoke("viewer_local_html", { request: { op: "close", instance, id, generation } }),
  revoke: cancelLocalHtmlGrant,
};
