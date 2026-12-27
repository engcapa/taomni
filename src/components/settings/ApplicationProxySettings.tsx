import { AppProxyPanel } from "./AppProxyPanel";
import { useLegacyAppProxyOwnerKey } from "./appProxyLegacyBridge";

export function ApplicationProxySettings({ testIdPrefix }: { testIdPrefix?: string } = {}) {
  const owner = useLegacyAppProxyOwnerKey();
  return <AppProxyPanel key={owner} testIdPrefix={testIdPrefix} />;
}
