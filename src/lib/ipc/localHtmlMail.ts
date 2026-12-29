import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { localHtmlTransport, type LocalHtmlLease } from "./localHtml";

export interface MailHtmlPermission {
  readonly scope: "session" | "persistent" | null;
  readonly pending: boolean;
  readonly active: boolean;
  readonly revision: string;
}

/** A revoke applies only to the exact permission and native instance inspected. */
export interface MailHtmlReview {
  readonly lease: LocalHtmlLease;
  readonly permission: MailHtmlPermission;
}

function check({ lease, permission }: MailHtmlReview): void {
  if (lease?.label !== "main" || !lease.instance ||
    !permission || ![null, "session", "persistent"].includes(permission.scope) ||
    typeof permission.active !== "boolean" || typeof permission.pending !== "boolean" ||
    typeof permission.revision !== "string" || !/^[a-zA-Z0-9._-]{1,256}$/.test(permission.revision)) {
    throw new Error("Invalid Mail permission state");
  }
}

export const localHtmlMailIpc = {
  async read(): Promise<MailHtmlReview> {
    const lease = await localHtmlTransport.attach();
    if (lease?.label !== "main" || !lease.instance) throw new Error("Main window required");
    const permission = await invoke<MailHtmlPermission>("viewer_local_html", {
      request: { op: "mailPermission", instance: lease.instance },
    });
    const result = { lease, permission };
    check(result);
    return result;
  },

  async revoke(review: MailHtmlReview): Promise<void> {
    check(review);
    const { lease, permission } = review;
    return invoke("viewer_local_html", {
      request: { op: "revokeMail", instance: lease.instance, revision: permission.revision },
    });
  },

  /** A wakeup contains no decisions or document identifiers. */
  listen(refresh: () => void) {
    return getCurrentWindow().listen("viewer-local-html-mail", () => refresh());
  },
};
