import { ExternalLink, Play } from "lucide-react";
import { getLocale, type TranslateFn } from "../../lib/i18n";
import type { SessionConfig } from "../../lib/ipc";
import { sessionCapabilities, type ConnectSession } from "../../lib/sessionCapabilities";
import type { MenuItem } from "../ContextMenu";

export function sessionConnectItems(session: SessionConfig, connect: ConnectSession | undefined, t: TranslateFn): MenuItem[] {
  const items: MenuItem[] = [{
    label: t("sessionTree.contextConnect"),
    icon: <Play className="w-3 h-3" />,
    disabled: !connect,
    onClick: () => connect?.(session),
  }];
  if (sessionCapabilities(session.session_type).detachedWindow) {
    items.push({
      label: getLocale() === "zh-CN" ? "在独立窗口中连接" : "Connect in New Window",
      testId: "context-menu-item-connect-detached",
      icon: <ExternalLink className="w-3 h-3" />,
      disabled: !connect,
      onClick: () => connect?.(session, "detached"),
    });
  }
  return items;
}
