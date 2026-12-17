/**
 * Reader context-menu rows for a link under the pointer.
 *
 * New hosts expose the narrow web-link boundary: HTTP(S) rows mirror the
 * shared "open internal (default) / open system / copy link" menu with a
 * one-time target override. Older hosts without the boundary keep the previous
 * single "Open link in browser" (system) action. Non-web anchors (`mailto:`)
 * always keep the legacy external action.
 */
import {
  getMailWebLinkDefaultTarget,
  isMailWebLinkHostAvailable,
} from "../../../../../src/lib/mail/webLinks";

export type MailWebLinkMenuTarget = "default" | "internal" | "system";

const MAIL_WEB_LINK_TEST_IDS = {
  openInternal: "context-menu-item-web-open-internal",
  openSystem: "context-menu-item-web-open-system",
  copyLink: "context-menu-item-web-copy-link",
} as const;

export interface MailWebLinkMenuRow {
  label: string;
  testId?: string;
  role?: "menuitemradio";
  checked?: boolean;
  detail?: string;
  onClick: () => void;
}

export interface BuildMailWebLinkMenuRowsArgs {
  href: string;
  open: (href: string, target?: MailWebLinkMenuTarget) => void;
  copy: (href: string) => void;
}

export function buildMailWebLinkMenuRows(args: BuildMailWebLinkMenuRowsArgs): MailWebLinkMenuRow[] {
  const { href, open, copy } = args;
  if (/^https?:/i.test(href) && isMailWebLinkHostAvailable()) {
    const defaultTarget = getMailWebLinkDefaultTarget();
    return [
      {
        label: "Open in built-in browser",
        testId: MAIL_WEB_LINK_TEST_IDS.openInternal,
        role: "menuitemradio",
        checked: defaultTarget === "internal",
        detail: defaultTarget === "internal" ? "Default" : undefined,
        onClick: () => open(href, "internal"),
      },
      {
        label: "Open in system browser",
        testId: MAIL_WEB_LINK_TEST_IDS.openSystem,
        role: "menuitemradio",
        checked: defaultTarget === "system",
        detail: defaultTarget === "system" ? "Default" : undefined,
        onClick: () => open(href, "system"),
      },
      {
        label: "Copy link",
        testId: MAIL_WEB_LINK_TEST_IDS.copyLink,
        onClick: () => copy(href),
      },
    ];
  }
  return [
    { label: "Copy link address", onClick: () => copy(href) },
    { label: "Open link in browser", onClick: () => open(href) },
  ];
}
