import { lazy, Suspense, useSyncExternalStore } from "react";
import { useT } from "../../lib/i18n";
import { offlineHtml } from "../../lib/openFile/offlineHtml";
import { BrowserCloseDialog } from "../../components/browser/BrowserCloseDialog";
import { BrowserLeaveConfirmDialog } from "../../components/browser/BrowserLeaveConfirmDialog";

const BrowserWorkspace = lazy(() =>
  import("../../components/browser/BrowserWorkspace").then((module) => ({ default: module.BrowserWorkspace })),
);
const OfflineHtmlWorkspace = lazy(() =>
  import("../../components/viewer/localHtml/OfflineHtmlWorkspace").then(module => ({ default: module.OfflineHtmlWorkspace })),
);

export interface BrowserSurfaceSlotProps {
  active: boolean;
  tabStripHost: HTMLElement | null;
}

/**
 * Main-window content surface for the built-in browser (design §1/§4.1).
 *
 * The browser module is lazy: nothing from `src/components/browser/` loads
 * until the user first enters Browser mode. Unmounting on mode exit releases
 * the native mount and hides the web view; returning re-opens the same group.
 */
export function BrowserSurfaceSlot({ active, tabStripHost }: BrowserSurfaceSlotProps) {
  const t = useT();
  const local = useSyncExternalStore(offlineHtml.subscribe, offlineHtml.getSnapshot);
  const dialogs = (
    <>
      <BrowserCloseDialog />
      <BrowserLeaveConfirmDialog />
    </>
  );
  if (!active) return dialogs;
  return (
    <>
    <div data-testid="browser-surface-slot" className="flex min-h-0 flex-1 flex-col">
      <Suspense
        fallback={(
          <div
            data-testid="browser-surface-loading"
            role="status"
            className="flex min-h-0 flex-1 items-center justify-center text-ui-body text-[var(--taomni-text-muted)]"
          >
            {t("browser.detached.loading")}
          </div>
        )}
      >
        {local.activeId || local.covered
          ? <OfflineHtmlWorkspace tabStripHost={tabStripHost} />
          : <BrowserWorkspace tabStripHost={tabStripHost} />}
      </Suspense>
    </div>
    {dialogs}
    </>
  );
}
