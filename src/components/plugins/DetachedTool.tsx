import { useState } from "react";
import type { Tab } from "../../types";
import { TunnelManager } from "../tunnel/TunnelManager";
import { MfaSessionPane } from "./MfaSessionPane";
import SocksCapSessionPane from "./SocksCapSessionPane";

export default function DetachedTool({ tab, onClose }: { tab: Tab; onClose: () => void }) {
  const [status, onStatusMessage] = useState("");
  return <div className="flex h-full flex-col">
    <div className="relative min-h-0 flex-1">
      {tab.type === "nettools" && <TunnelManager onClose={onClose} onStatusMessage={onStatusMessage} />}
      {tab.type === "mfa" && <MfaSessionPane tabId={tab.id} active view="manager" onStatusMessage={onStatusMessage} />}
      {tab.type === "sockscap" && <SocksCapSessionPane tabId={tab.id} active onClose={onClose} onStatusMessage={onStatusMessage} />}
    </div>
    {status && <div role="status" className="px-2 text-ui-small select-text">{status}</div>}
  </div>;
}
