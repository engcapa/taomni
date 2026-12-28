import { invoke } from "@tauri-apps/api/core";

/** The caller may return an unused grant but cannot select another window. */
export function cancelLocalHtmlGrant(grantId: string): Promise<void> {
  return invoke<void>("viewer_local_html_cancel_grant", { grantId });
}
