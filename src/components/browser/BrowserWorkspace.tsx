import { BrowserChrome } from "./BrowserChrome";

export interface BrowserWorkspaceProps {
  /** ControlBar-provided mount point for the main-window tab strip. */
  tabStripHost: HTMLElement | null;
}

/**
 * Main-window browser surface (`activeSideTab === "browser"`).
 *
 * The tab strip is portaled into the ControlBar host so there is exactly one
 * tab row and no second tab bar; when the host is absent the strip is skipped
 * and the browser degrades to address/content only.
 */
export function BrowserWorkspace({ tabStripHost }: BrowserWorkspaceProps) {
  return <BrowserChrome windowKind="main" tabStripHost={tabStripHost} />;
}
