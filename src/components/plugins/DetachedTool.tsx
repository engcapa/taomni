import { useEffect, useState } from "react";
import { storage } from "../../lib/storage";
import { MFA_COMMITTED } from "../../lib/storageSignals";
import type { Tab } from "../../types";
import { TunnelManager } from "../tunnel/TunnelManager";
import { MfaSessionPane } from "./MfaSessionPane";
import SocksCapSessionPane from "./SocksCapSessionPane";

export default function DetachedTool({ tab, onClose }: { tab: Tab; onClose: () => void }) {
  const [status, onStatusMessage] = useState("");
  // The detached manager has no shell status bar. Its IPC adapter emits
  // same-window commits only, without transmitting any account material.
  useEffect(() => {
    if (tab.type !== "mfa") return;
    const committed = () => void storage.wake("totp").catch(() => {});
    window.addEventListener(MFA_COMMITTED, committed);
    return () => window.removeEventListener(MFA_COMMITTED, committed);
  }, [tab.type]);
  return <div className="flex h-full flex-col">
    <div className="relative min-h-0 flex-1">
      {tab.type === "nettools" && <TunnelManager onClose={onClose} onStatusMessage={onStatusMessage} />}
      {tab.type === "mfa" && <MfaSessionPane tabId={tab.id} active view="manager" onStatusMessage={onStatusMessage} />}
      {tab.type === "sockscap" && <SocksCapSessionPane tabId={tab.id} active onClose={onClose} onStatusMessage={onStatusMessage} />}
    </div>
    {status && <div role="status" className="px-2 text-ui-small select-text">{status}</div>}
  </div>;
}
