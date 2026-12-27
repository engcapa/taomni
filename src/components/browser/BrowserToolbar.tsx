import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Bookmark as BookmarkIcon,
  Download,
  Ellipsis,
  FileText,
  MoreHorizontal,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  Star,
  Trash2,
  ExternalLink,
  Square,
  ZoomIn,
  ZoomOut,
  Plus,
  History as HistoryIcon,
} from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserBookmark, BrowserTab } from "../../lib/ipc/browser";
import { readBrowserBookmarks, runBrowserAction, selectInFlightDownloadCount, useBrowserStore } from "../../stores/browserStore";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { AnchoredMenu } from "../ui/AnchoredMenu";
import { IconButton } from "../ui/IconButton";
import type { MenuItem } from "../ContextMenu";
import { executeBrowserCommand } from "./browserCommands";
import { BrowserIdentityPicker } from "./BrowserIdentityPicker";
import { BrowserAddressBar } from "./BrowserAddressBar";
import { isBookmarkedUrl, onBrowserLibraryChange, openBookmarkEditorForTab } from "./bookmarks";

export interface BrowserToolbarProps {
  tab: BrowserTab | null;
}

export function BrowserToolbar({ tab }: BrowserToolbarProps) {
  const t = useT();
  const toolbarRef = useRef<HTMLDivElement>(null);
  const moreRef = useRef<HTMLButtonElement>(null);
  const overflowRef = useRef<HTMLButtonElement>(null);
  const [width, setWidth] = useState(0);
  const [openMenu, setOpenMenu] = useState<"more" | "overflow" | null>(null);
  const [bookmarks, setBookmarks] = useState<BrowserBookmark[]>([]);
  const identityLease = useBrowserStore(s=>s.leaseId);
  const panel = useBrowserStore((s) => s.panel);
  const pendingRestore = useBrowserStore((s) => s.snapshot?.pendingRestore ?? null);
  const transfer = useBrowserStore((s) => s.transfer);
  const inFlight = useBrowserStore(selectInFlightDownloadCount);

  const tabId = tab?.id ?? "";
  const isWeb = tab?.kind === "web";
  const isLocal = tab?.kind === "local";
  const loading = isWeb && tab?.phase === "loading";
  const committedUrl = isWeb ? (tab?.committedUrl ?? null) : null;
  const zoomPercent = Math.round((tab?.zoom ?? 1) * 100);
  const compact = width > 0 && width < 660;
  const tight = width > 0 && width < 520;

  useEffect(() => {
    const el = toolbarRef.current;
    if (!el) return undefined;
    const measure = () => setWidth(el.getBoundingClientRect().width || el.clientWidth);
    measure();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      const items = await readBrowserBookmarks().catch(() => []);
      if (!cancelled) setBookmarks(items);
    };
    setBookmarks([]);
    void load();
    const off = onBrowserLibraryChange(() => void load());
    return () => {cancelled = true; off();};
  }, [identityLease]);

  const bookmarked = isBookmarkedUrl(bookmarks, committedUrl);

  const closeMenu = useCallback(() => setOpenMenu(null), []);

  const menuAction = useCallback((command: string, options: { tabId?: string } = {}) => {
    setOpenMenu(null);
    void executeBrowserCommand(command, { source: "toolbar-menu", ...options });
  }, []);

  const restoreSession = () => {
    setOpenMenu(null);
    if (!pendingRestore) return;
    useBrowserStore.getState().setRestoreBusy(true);
    void runBrowserAction({ type: "session.restore", generation: pendingRestore.generation }).finally(() => {
      useBrowserStore.getState().setRestoreBusy(false);
    });
  };

  const moreItems = useMemo<MenuItem[]>(() => {
    const items: MenuItem[] = [
      {
        label: t("browser.newTab"),
        testId: "browser-menu-new-tab",
        icon: <Plus className="size-3.5" aria-hidden="true" />,
        onClick: () => menuAction("newTab"),
      },
    ];
    if (pendingRestore && pendingRestore.totalRestorable > 0) {
      items.push({
        label: t("browser.restoreSession"),
        testId: "browser-restore-session",
        icon: <RotateCcw className="size-3.5" aria-hidden="true" />,
        detail: String(pendingRestore.totalRestorable),
        disabled: transfer !== null,
        onClick: restoreSession,
      });
    }
    items.push(
      { label: "", separator: true, onClick: () => undefined },
      {
        label: t("browser.bookmarks"),
        testId: "browser-menu-bookmarks",
        icon: <BookmarkIcon className="size-3.5" aria-hidden="true" />,
        onClick: () => menuAction("bookmarks"),
      },
      {
        label: t("browser.history"),
        testId: "browser-menu-history",
        icon: <HistoryIcon className="size-3.5" aria-hidden="true" />,
        onClick: () => menuAction("history"),
      },
      {
        label: t("browser.downloads"),
        testId: "browser-menu-downloads",
        icon: <Download className="size-3.5" aria-hidden="true" />,
        onClick: () => menuAction("downloads"),
      },
      {
        label: t("browser.find"),
        testId: "browser-menu-find",
        icon: <Search className="size-3.5" aria-hidden="true" />,
        disabled: isLocal || !isWeb,
        onClick: () => menuAction("find"),
      },
      { label: "", separator: true, onClick: () => undefined },
      {
        label: t("browser.zoomLevel", { percent: zoomPercent }),
        testId: "browser-zoom-level",
        sectionHeader: true,
        onClick: () => undefined,
      },
      {
        label: t("browser.zoomIn"),
        testId: "browser-zoom-in",
        icon: <ZoomIn className="size-3.5" aria-hidden="true" />,
        disabled: !isWeb,
        onClick: () => menuAction("zoomIn"),
      },
      {
        label: t("browser.zoomOut"),
        testId: "browser-zoom-out",
        icon: <ZoomOut className="size-3.5" aria-hidden="true" />,
        disabled: !isWeb,
        onClick: () => menuAction("zoomOut"),
      },
      {
        label: t("browser.zoomReset"),
        testId: "browser-zoom-reset",
        icon: <RefreshCw className="size-3.5" aria-hidden="true" />,
        disabled: !isWeb,
        onClick: () => menuAction("zoomReset"),
      },
      { label: "", separator: true, onClick: () => undefined },
      {
        label: t("browser.openInSystem"),
        testId: "browser-menu-open-system",
        icon: <ExternalLink className="size-3.5" aria-hidden="true" />,
        disabled: !committedUrl,
        onClick: () => menuAction("openInSystem", tabId ? { tabId } : {}),
      },
      {
        label: t("browser.reopenClosedTab"),
        testId: "browser-menu-reopen",
        icon: <RotateCcw className="size-3.5" aria-hidden="true" />,
        onClick: () => menuAction("reopen"),
      },
      {
        label: t("browser.clearBrowsingData"),
        testId: "browser-menu-clear-data",
        icon: <Trash2 className="size-3.5" aria-hidden="true" />,
        onClick: () => menuAction("clearBrowsingData"),
      },
      {
        label: t("browser.settings"),
        testId: "browser-menu-settings",
        icon: <Settings className="size-3.5" aria-hidden="true" />,
        onClick: () => {
          setOpenMenu(null);
          openSettingsSection("browser");
        },
      },
    );
    return items;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [committedUrl, isLocal, isWeb, menuAction, pendingRestore, t, tabId, transfer, zoomPercent]);

  const overflowItems = useMemo<MenuItem[]>(() => [
    {
      label: t("browser.forward"),
      testId: "browser-overflow-forward",
      icon: <ArrowRight className="size-3.5" aria-hidden="true" />,
      disabled: !isWeb || !tab?.canGoForward,
      onClick: () => menuAction("forward"),
    },
    {
      label: bookmarked ? t("browser.editBookmark") : t("browser.addBookmark"),
      testId: "browser-overflow-bookmark",
      icon: <Star className="size-3.5" aria-hidden="true" />,
      disabled: !committedUrl,
      onClick: () => {
        setOpenMenu(null);
        void openBookmarkEditorForTab(tab);
      },
    },
    {
      label: t("browser.bookmarks"),
      testId: "browser-overflow-bookmarks",
      icon: <BookmarkIcon className="size-3.5" aria-hidden="true" />,
      onClick: () => menuAction("bookmarks"),
    },
    {
      label: t("browser.downloads"),
      testId: "browser-overflow-downloads",
      icon: <Download className="size-3.5" aria-hidden="true" />,
      onClick: () => menuAction("downloads"),
    },
  ], [bookmarked, committedUrl, isWeb, menuAction, t, tab]);

  const stopOrReload = loading ? (
    <IconButton
      className="browser-icon-btn"
      data-testid="browser-stop"
      label={t("browser.stopLoading")}
      onClick={() => void executeBrowserCommand("stop", { source: "toolbar" })}
    >
      <Square className="size-3.5" aria-hidden="true" />
    </IconButton>
  ) : (
    <IconButton
      className="browser-icon-btn"
      data-testid="browser-reload"
      label={t("browser.reload")}
      disabled={!isWeb}
      onClick={() => void executeBrowserCommand("reload", { source: "toolbar" })}
    >
      <RefreshCw className="size-4" aria-hidden="true" />
    </IconButton>
  );

  const webActions = (
    <>
      <IconButton
        className="browser-icon-btn"
        data-testid="browser-bookmark"
        label={bookmarked ? t("browser.editBookmark") : t("browser.addBookmark")}
        aria-pressed={bookmarked}
        data-active={bookmarked || undefined}
        disabled={!committedUrl}
        onClick={() => void openBookmarkEditorForTab(tab)}
      >
        <Star className="size-4" fill={bookmarked ? "currentColor" : "none"} aria-hidden="true" />
      </IconButton>
      <IconButton
        className="browser-icon-btn"
        data-testid="browser-bookmarks"
        label={t("browser.bookmarks")}
        data-active={panel === "bookmarks" || undefined}
        aria-pressed={panel === "bookmarks"}
        onClick={() => void executeBrowserCommand("bookmarks", { source: "toolbar" })}
      >
        <BookmarkIcon className="size-4" aria-hidden="true" />
      </IconButton>
    </>
  );

  return (
    <div className="browser-toolbar" data-testid="browser-toolbar" ref={toolbarRef}>
      <BrowserIdentityPicker width={width} />
      {isWeb && (
        <div className="browser-toolbar-group">
          <IconButton
            className="browser-icon-btn"
            data-testid="browser-back"
            label={t("browser.back")}
            disabled={!isWeb || !tab?.canGoBack}
            onClick={() => void executeBrowserCommand("back", { source: "toolbar" })}
          >
            <ArrowLeft className="size-4" aria-hidden="true" />
          </IconButton>
          {!tight && (
            <IconButton
              className="browser-icon-btn"
              data-testid="browser-forward"
              label={t("browser.forward")}
              disabled={!isWeb || !tab?.canGoForward}
              onClick={() => void executeBrowserCommand("forward", { source: "toolbar" })}
            >
              <ArrowRight className="size-4" aria-hidden="true" />
            </IconButton>
          )}
          {stopOrReload}
        </div>
      )}
      {isWeb && tab ? (
        <BrowserAddressBar tab={tab} compact={compact} />
      ) : isLocal && tab ? (
        <div className="browser-address-shell" data-testid="browser-local-address">
          <span className="browser-address-icon" aria-hidden="true"><FileText size={15} /></span>
          <span className="browser-address-engine" style={{ borderLeft: 0, paddingLeft: 0 }}>
            {t("html.localFileTag")}
          </span>
          <bdi className="browser-address-input" dir="ltr" title={tab.local?.path ?? ""} style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {tab.local?.path ?? ""}
          </bdi>
          {tab.local?.readOnlyReason && (
            <span className="browser-address-insecure" data-testid="browser-local-readonly">{t("html.readOnly")}</span>
          )}
        </div>
      ) : (
        <div className="browser-address-shell" aria-hidden="true" />
      )}
      <div className="browser-toolbar-spacer" />
      {!compact && isWeb && <div className="browser-toolbar-group">{webActions}</div>}
      {!compact && isLocal && (
        <div className="browser-toolbar-group">
          <IconButton
            className="browser-icon-btn"
            data-testid="browser-bookmarks"
            label={t("browser.bookmarks")}
            data-active={panel === "bookmarks" || undefined}
            aria-pressed={panel === "bookmarks"}
            onClick={() => void executeBrowserCommand("bookmarks", { source: "toolbar" })}
          >
            <BookmarkIcon className="size-4" aria-hidden="true" />
          </IconButton>
        </div>
      )}
      <div className="browser-toolbar-group">
        <IconButton
          className="browser-icon-btn"
          data-testid="browser-downloads"
          label={t("browser.downloads")}
          data-active={panel === "downloads" || undefined}
          aria-pressed={panel === "downloads"}
          onClick={() => void executeBrowserCommand("downloads", { source: "toolbar" })}
        >
          <Download className="size-4" aria-hidden="true" />
          {inFlight > 0 && (
            <span className="browser-badge" data-testid="browser-downloads-badge" aria-label={t("browser.downloadsInFlight", { count: inFlight })}>
              {inFlight}
            </span>
          )}
        </IconButton>
        <IconButton
          ref={moreRef}
          className="browser-icon-btn"
          data-testid="browser-more"
          label={t("browser.moreActions")}
          aria-haspopup="menu"
          aria-expanded={openMenu === "more"}
          onClick={() => setOpenMenu((current) => (current === "more" ? null : "more"))}
        >
          <MoreHorizontal className="size-4" aria-hidden="true" />
        </IconButton>
        {compact && (
          <IconButton
            ref={overflowRef}
            className="browser-icon-btn"
            data-testid="browser-overflow-menu"
            label={t("browser.overflowMenu")}
            aria-haspopup="menu"
            aria-expanded={openMenu === "overflow"}
            onClick={() => setOpenMenu((current) => (current === "overflow" ? null : "overflow"))}
          >
            <Ellipsis className="size-4" aria-hidden="true" />
          </IconButton>
        )}
      </div>
      {openMenu === "more" && moreRef.current && (
        <AnchoredMenu
          anchor={moreRef}
          side="below"
          items={moreItems}
          onClose={closeMenu}
          testId="browser-more-menu"
          ariaLabel={t("browser.moreActions")}
        />
      )}
      {compact && openMenu === "overflow" && overflowRef.current && (
        <AnchoredMenu
          anchor={overflowRef}
          side="below"
          items={overflowItems}
          onClose={closeMenu}
          testId="browser-overflow-menu-list"
          ariaLabel={t("browser.overflowMenu")}
        />
      )}
    </div>
  );
}
