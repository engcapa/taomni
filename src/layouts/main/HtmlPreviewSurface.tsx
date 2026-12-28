import { lazy, Suspense, useCallback, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { useT } from "../../lib/i18n";
import { offlineHtml } from "../../lib/openFile/offlineHtml";
import { HtmlPreviewHome } from "../../components/viewer/localHtml/HtmlPreviewHome";
import { useVaultStore } from "../../stores/vaultStore";

const OfflineHtmlWorkspace = lazy(() =>
  import("../../components/viewer/localHtml/OfflineHtmlWorkspace").then(module => ({ default: module.OfflineHtmlWorkspace })),
);

/** The local viewer never mounts an online group. A last close or a move
 * leaves an explicit file picker and any outstanding recovery references. */
export function HtmlPreviewSurface({ tabStripHost }: { tabStripHost: HTMLElement | null }) {
  const t = useT();
  const state = useSyncExternalStore(offlineHtml.subscribe, offlineHtml.getSnapshot);
  const locked = useVaultStore(s => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  // A successful publication unmounts the picker before its promise settles.
  // Only leaving this surface, locking it or starting a new selection cancels it.
  const selection = useRef<AbortController | null>(null);
  const beginSelection = useCallback(() => {
    selection.current?.abort();
    selection.current = new AbortController();
    return selection.current.signal;
  }, []);
  useLayoutEffect(() => () => selection.current?.abort(), [locked, state.covered]);
  return (
    <div data-testid="html-preview-surface" className="flex min-h-0 min-w-0 flex-1 flex-col">
      {locked || state.covered ? (
        <section role="status" className="html-doc-pending" data-testid="html-document-locked">
          <h2>{t("html.lockedTitle")}</h2>
          <p>{t("html.lockedBody")}</p>
        </section>
      ) : state.activeId ? (
        <Suspense fallback={<p role="status" className="html-doc-status">{t("html.loading")}</p>}>
          <OfflineHtmlWorkspace tabStripHost={tabStripHost} />
        </Suspense>
      ) : <HtmlPreviewHome beginSelection={beginSelection} />}
    </div>
  );
}
