import { useEffect, useLayoutEffect, useState, useSyncExternalStore } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useT } from "../../../lib/i18n";
import { offlineHtml } from "../../../lib/openFile/offlineHtml";
import { readPendingLocalHtml } from "../../../lib/openFile/localHtmlRecovery";
import { useHasPendingHtml } from "../../../lib/openFile/pendingHtmlChanges";
import { useAppStore } from "../../../stores/appStore";
import { useVaultStore } from "../../../stores/vaultStore";
import { Button } from "../../ui/Button";
import { LocalHtmlPendingPanel } from "./LocalHtmlPendingPanel";
import { HtmlPreviewLocked, OfflineHtmlWorkspace } from "./OfflineHtmlWorkspace";

function leaveEmptySurface() {
  const app = useAppStore.getState();
  const live = offlineHtml.getSnapshot();
  if (app.activeSideTab !== "html-preview" || live.activeId || live.covered || readPendingLocalHtml().length) return;
  app.setActiveSideTab(app.htmlReturnTab ?? "home");
}

function focusPreview(id: string) {
  requestAnimationFrame(() => {
    if (useAppStore.getState().activeSideTab !== "html-preview" || offlineHtml.getSnapshot().activeId !== id ||
      document.activeElement !== document.body) return;
    document.getElementById(`html-tab-${id}`)?.focus();
  });
}

export function HtmlPreviewSurface({ tabStripHost }: { tabStripHost: HTMLElement | null }) {
  const t = useT();
  const state = useSyncExternalStore(offlineHtml.subscribe, offlineHtml.getSnapshot);
  const pending = useHasPendingHtml();
  const [showCards, setShowCards] = useState(false);
  const locked = useVaultStore(v => v.requiresUnlock || v.state === "locked" || v.transitionPending);
  const covered = state.covered || locked;
  const [signal, setSignal] = useState<AbortSignal>();

  // The scope survives a successful open, including the first publication
  // before the card removes its reference. Leaving or locking cancels late
  // grants and native file picker replies.
  useLayoutEffect(() => {
    if (covered) return;
    const controller = new AbortController();
    setSignal(controller.signal);
    return () => controller.abort();
  }, [covered]);

  useEffect(() => {
    if (!pending || covered || !state.activeId) setShowCards(false);
    if (!pending && !state.covered && !state.activeId) leaveEmptySurface();
  }, [state, pending, covered]);

  if (covered) return <HtmlPreviewLocked />;
  const showList = !state.activeId || showCards;
  const Chevron = showCards ? ChevronDown : ChevronRight;
  return (
    <section data-testid="html-preview-surface" aria-label={t("html.workspaceTitle")}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--taomni-bg)] text-ui-body">
      {pending && state.activeId && (
        <Button variant="ghost" data-testid="html-recovery-toggle" className="self-start"
          aria-expanded={showCards} aria-controls="html-recovery-list" onClick={() => setShowCards(open => !open)}>
          <Chevron className="size-3.5" aria-hidden="true" />{t("html.restoreCardTitle")}
        </Button>
      )}
      {pending && <div id="html-recovery-list" hidden={!showList}
        className={state.activeId ? "max-h-[40%] overflow-auto" : "min-h-0 flex-1 overflow-auto"}>
        {signal && !signal.aborted &&
          <LocalHtmlPendingPanel signal={signal} expanded={showList} onOpened={id => {
            setShowCards(false);
            focusPreview(id);
          }} />}
      </div>}
      {state.activeId && <OfflineHtmlWorkspace tabStripHost={tabStripHost} onEmpty={leaveEmptySurface} />}
    </section>
  );
}
