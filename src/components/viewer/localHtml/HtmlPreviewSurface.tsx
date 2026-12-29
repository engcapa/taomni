import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useT } from "../../../lib/i18n";
import { offlineHtml } from "../../../lib/openFile/offlineHtml";
import { readPendingLocalHtml } from "../../../lib/openFile/localHtmlRecovery";
import { useHasPendingHtml } from "../../../lib/openFile/pendingHtmlChanges";
import { useAppStore } from "../../../stores/appStore";
import { useVaultStore } from "../../../stores/vaultStore";
import { Button } from "../../ui/Button";
import { HtmlPreviewHome } from "./HtmlPreviewHome";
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
  // A directly selected picker can stay empty. Transient file and recovery
  // entries go back to their caller once both tabs and references are gone.
  const [startedEmpty] = useState(() => !state.activeId && !pending && !covered);
  const selection = useRef<AbortController | null>(null);
  // The first successful publication unmounts the chooser. Keep its signal
  // live until it records the file or consumes the chosen recovery reference.
  const beginSelection = useCallback(() => {
    selection.current?.abort();
    selection.current = new AbortController();
    return selection.current.signal;
  }, []);
  useLayoutEffect(() => () => selection.current?.abort(), [covered]);

  useEffect(() => {
    if (!pending || covered || !state.activeId) setShowCards(false);
    if (!startedEmpty && !pending && !covered && !state.activeId) leaveEmptySurface();
  }, [state, pending, covered, startedEmpty]);

  if (covered) return <HtmlPreviewLocked />;
  const Chevron = showCards ? ChevronDown : ChevronRight;
  return (
    <section data-testid="html-preview-surface" aria-label={t("html.workspaceTitle")}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--taomni-bg)] text-ui-body">
      {!state.activeId && <HtmlPreviewHome beginSelection={beginSelection} onOpened={focusPreview} />}
      {state.activeId && pending && (
        <Button variant="ghost" data-testid="html-recovery-toggle" className="self-start"
          aria-expanded={showCards} aria-controls="html-recovery-list" onClick={() => setShowCards(open => !open)}>
          <Chevron className="size-3.5" aria-hidden="true" />{t("html.restoreCardTitle")}
        </Button>
      )}
      {state.activeId && pending && <div id="html-recovery-list" hidden={!showCards} className="max-h-[40%] overflow-auto">
        <LocalHtmlPendingPanel beginSelection={beginSelection} expanded={showCards} onOpened={id => {
          setShowCards(false);
          focusPreview(id);
        }} />
      </div>}
      {state.activeId && <OfflineHtmlWorkspace tabStripHost={tabStripHost}
        onEmpty={startedEmpty ? undefined : leaveEmptySurface} />}
    </section>
  );
}
