import { Download } from "lucide-react";
import { useT } from "../../lib/i18n";
import { executeBrowserCommand } from "../browser/browserCommands";
import { selectInFlightDownloadCount, useBrowserStore } from "../../stores/browserStore";
import { useAppStore } from "../../stores/appStore";

/**
 * Status-bar entry for in-flight browser downloads (design §7).
 *
 * The count comes from the browser snapshot; clicking reveals the browser
 * surface when needed and opens its downloads panel through the shared command
 * router so main-window and detached-window behaviour stay identical.
 */
export function BrowserDownloadsStatus() {
  const t = useT();
  const count = useBrowserStore(selectInFlightDownloadCount);
  if (count <= 0) return null;
  const label = t("browser.downloadsInFlight", { count });
  return (
    <button
      type="button"
      data-testid="browser-downloads-indicator"
      title={label}
      aria-label={label}
      className="flex min-h-5 min-w-0 items-center gap-1 rounded px-1 text-[var(--taomni-status-text)] hover:bg-[var(--taomni-hover)] focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--taomni-accent)]"
      onClick={() => {
        const app = useAppStore.getState();
        if (app.activeSideTab !== "browser") app.setActiveSideTab("browser");
        void executeBrowserCommand("downloads", { source: "status-bar" });
      }}
    >
      <Download className="w-3 h-3 shrink-0" aria-hidden="true" />
      <span className="truncate">{label}</span>
    </button>
  );
}
