/**
 * Reader context-menu rows for a link under the pointer.
 *
 * New hosts expose the narrow web-link boundary: HTTP(S) rows mirror the
 * shared "module options / open system / copy link" menu with a
 * one-time target override. Older hosts without the boundary keep the previous
 * single "Open link in browser" (system) action. Non-web anchors (`mailto:`)
 * always keep the legacy external action.
 */
import { t } from "../../../../../src/lib/i18n";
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
    const moduleDefault = defaultTarget === "internal" || defaultTarget === "plugin";
    const options = t("webLinks.pluginMenu");
    const moduleLabel = options === "webLinks.pluginMenu" ? t("links.openInternal") : options;
    return [
      {
        label: moduleLabel,
        testId: MAIL_WEB_LINK_TEST_IDS.openInternal,
        role: "menuitemradio",
        checked: moduleDefault,
        detail: moduleDefault ? t("links.default") : undefined,
        onClick: () => open(href, "internal"),
      },
      {
        label: t("links.openSystem"),
        testId: MAIL_WEB_LINK_TEST_IDS.openSystem,
        role: "menuitemradio",
        checked: defaultTarget === "system",
        detail: defaultTarget === "system" ? t("links.default") : undefined,
        onClick: () => open(href, "system"),
      },
      {
        label: t("links.copyLink"),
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
