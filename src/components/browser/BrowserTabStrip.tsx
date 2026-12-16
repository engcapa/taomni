import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  AppWindow,
  ArrowLeftRight,
  ChevronLeft,
  ChevronRight,
  FileText,
  Globe,
  Loader2,
  Pin,
  Plus,
  X,
} from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserTab } from "../../lib/ipc/browser";
import { writeText } from "../../lib/clipboard";
import { getAppPlatform } from "../../lib/runtime";
import { runBrowserAction, useBrowserStore } from "../../stores/browserStore";
import { ContextMenu, type MenuItem } from "../ContextMenu";
import { executeBrowserCommand } from "./browserCommands";
import { tabDisplayTitle } from "./browserUi";
import { requestBrowserClose } from "../../lib/browser/closeCoordinator";

export interface BrowserTabStripProps {
  windowKind: "main" | "detached";
}

const EMPTY_TABS: BrowserTab[] = [];
const IS_MAC = getAppPlatform() === "macos";
const mod = (key: string) => (IS_MAC ? `⌘${key}` : `Ctrl+${key}`);

function tabIcon(tab: BrowserTab) {
  if (tab.phase === "loading") return <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />;
  if (tab.phase === "failed" || tab.phase === "crashed") return <AlertTriangle className="size-3.5" aria-hidden="true" />;
  if (tab.kind === "local") return <FileText className="size-3.5" aria-hidden="true" />;
  return <Globe className="size-3.5" aria-hidden="true" />;
}

/**
 * Browser tab strip. In the main window it is portaled into the ControlBar
 * host; in a detached window it renders inline. Closing successor rules are
 * owned by Core — the UI only sends the close action and waits for the
 * authoritative snapshot.
 */
export function BrowserTabStrip({ windowKind }: BrowserTabStripProps) {
  const t = useT();
  const allTabs = useBrowserStore((s) => s.snapshot?.group.tabs ?? EMPTY_TABS);
  const activeTabId = useBrowserStore((s) => s.snapshot?.group.activeTabId ?? null);
  const transfer = useBrowserStore((s) => s.transfer);
  const tabs = useMemo(() => [...allTabs].sort((a, b) => a.order - b.order), [allTabs]);

  const scrollRef = useRef<HTMLDivElement>(null);
  const tabRefs = useRef(new Map<string, HTMLDivElement>());
  const [overflow, setOverflow] = useState({ overflow: false, atStart: true, atEnd: true });
  const [menu, setMenu] = useState<{ tabId: string; x: number; y: number } | null>(null);
  const [draggingId, setDraggingId] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<{ id: string; side: "before" | "after" } | null>(null);

  const updateOverflow = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    const max = el.scrollWidth - el.clientWidth;
    setOverflow({
      overflow: max > 4,
      atStart: el.scrollLeft <= 2,
      atEnd: el.scrollLeft >= max - 2,
    });
  }, []);

  useEffect(() => {
    updateOverflow();
    const el = scrollRef.current;
    if (!el) return undefined;
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", updateOverflow);
      return () => window.removeEventListener("resize", updateOverflow);
    }
    const observer = new ResizeObserver(updateOverflow);
    observer.observe(el);
    return () => observer.disconnect();
  }, [tabs.length, updateOverflow]);

  const scrollBy = (direction: "left" | "right") => {
    const el = scrollRef.current;
    if (!el) return;
    el.scrollBy({ left: (direction === "left" ? -1 : 1) * Math.max(120, el.clientWidth * 0.7), behavior: "smooth" });
  };

  const focusTabElement = (tabId: string | undefined) => {
    if (!tabId) return;
    const el = tabRefs.current.get(tabId);
    el?.focus({ preventScroll: true });
    el?.scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  const activateTab = (tabId: string, focusTab = false) => {
    void executeBrowserCommand("selectTab", { source: "tab-strip", tabId }).then((handled) => {
      if (handled && !focusTab) {
        useBrowserStore.getState().requestPageFocus();
        void runBrowserAction({ type: "focus", target: "page", tabId });
      }
    });
    if (focusTab) focusTabElement(tabId);
  };

  const closeTab = (tabId: string) => {
    void executeBrowserCommand("closeTab", { source: "tab-strip", tabId }).then((handled) => {
      if (!handled) return;
      // Canceled closes keep the tab; do not steal focus from the decision dialog.
      const snapshot = useBrowserStore.getState().snapshot;
      if (!snapshot) return;
      if (snapshot.group.tabs.some((tab) => tab.id === tabId)) return;
      useBrowserStore.getState().requestPageFocus();
    });
  };

  const moveTabTo = (tabId: string, toIndex: number) => {
    const clamped = Math.max(0, Math.min(tabs.length - 1, toIndex));
    void runBrowserAction({ type: "move", tabId, toIndex: clamped });
  };

  const copyTabUrl = (tab: BrowserTab) => {
    if (!tab.committedUrl) return;
    void writeText(tab.committedUrl)
      .then(() => useBrowserStore.getState().pushNotice({ code: "url-copied" }))
      .catch(() => useBrowserStore.getState().pushNotice({ code: "url-copy-failed" }));
  };

  const openContextMenu = (tab: BrowserTab, x: number, y: number) => {
    setMenu({ tabId: tab.id, x, y });
  };

  const buildMenuItems = (tab: BrowserTab): MenuItem[] => {
    const index = tabs.findIndex((item) => item.id === tab.id);
    const first = index <= 0;
    const last = index >= tabs.length - 1;
    const items: MenuItem[] = [
      {
        label: t("browser.closeTab"),
        testId: "browser-tab-menu-close",
        shortcut: mod("W"),
        onClick: () => closeTab(tab.id),
      },
      {
        label: t("browser.closeOtherTabs"),
        testId: "browser-tab-menu-close-others",
        disabled: tabs.length <= 1,
        onClick: () => void requestBrowserClose("closeOthers", { tabId: tab.id, source: "tab-menu" }),
      },
      {
        label: t("browser.closeTabsRight"),
        testId: "browser-tab-menu-close-right",
        disabled: last,
        onClick: () => void requestBrowserClose("closeRight", { tabId: tab.id, source: "tab-menu" }),
      },
      {
        label: t("browser.closeAllTabs"),
        testId: "browser-tab-menu-close-all",
        onClick: () => void requestBrowserClose("closeAll", { source: "tab-menu" }),
      },
      { label: "", separator: true, onClick: () => undefined },
      {
        label: tab.pinned ? t("browser.unpinTab") : t("browser.pinTab"),
        testId: "browser-tab-menu-pin",
        icon: <Pin className="size-3.5" aria-hidden="true" />,
        onClick: () => void runBrowserAction({ type: "pin", tabId: tab.id, pinned: !tab.pinned }),
      },
      {
        label: t("browser.moveTabLeft"),
        testId: "browser-tab-menu-move-left",
        disabled: first,
        onClick: () => moveTabTo(tab.id, index - 1),
      },
      {
        label: t("browser.moveTabRight"),
        testId: "browser-tab-menu-move-right",
        disabled: last,
        onClick: () => moveTabTo(tab.id, index + 1),
      },
    ];
    if (windowKind === "main") {
      items.push({
        label: t("browser.moveTabToDetached"),
        testId: "browser-tab-menu-move-detached",
        icon: <AppWindow className="size-3.5" aria-hidden="true" />,
        disabled: transfer !== null,
        onClick: () => {
          setMenu(null);
          void executeBrowserCommand("moveTabDetached", { source: "tab-menu", tabId: tab.id });
        },
      });
    }
    items.push(
      { label: "", separator: true, onClick: () => undefined },
      {
        label: t("browser.copyUrl"),
        testId: "browser-tab-menu-copy-url",
        disabled: !tab.committedUrl,
        onClick: () => copyTabUrl(tab),
      },
      {
        label: t("browser.openInSystem"),
        testId: "browser-tab-menu-open-system",
        disabled: !tab.committedUrl,
        onClick: () => {
          setMenu(null);
          void executeBrowserCommand("openInSystem", { source: "tab-menu", tabId: tab.id });
        },
      },
    );
    return items;
  };

  const menuTab = menu ? tabs.find((tab) => tab.id === menu.tabId) ?? null : null;

  return (
    <div
      className="browser-tab-strip"
      data-testid="browser-tab-strip"
      data-window-kind={windowKind}
      role="tablist"
      aria-label={t("browser.tabStripLabel")}
      onDragOver={(event) => {
        if (draggingId) event.preventDefault();
      }}
    >
      {overflow.overflow && (
        <button
          type="button"
          className="browser-new-tab"
          data-testid="browser-tab-scroll-left"
          aria-label={t("browser.scrollTabsLeft")}
          title={t("browser.scrollTabsLeft")}
          disabled={overflow.atStart}
          onClick={() => scrollBy("left")}
        >
          <ChevronLeft size={15} aria-hidden="true" />
        </button>
      )}
      <div
        ref={scrollRef}
        className="browser-tab-scroll"
        onScroll={updateOverflow}
        onWheel={(event) => {
          if (!scrollRef.current || event.deltaY === 0) return;
          if (scrollRef.current.scrollWidth > scrollRef.current.clientWidth) {
            scrollRef.current.scrollLeft += event.deltaY;
          }
        }}
      >
        {tabs.map((tab, index) => {
          const active = tab.id === activeTabId;
          const title = tabDisplayTitle(tab, t);
          const isDrop = dropTarget?.id === tab.id;
          return (
            <div
              key={tab.id}
              ref={(node) => {
                if (node) tabRefs.current.set(tab.id, node);
                else tabRefs.current.delete(tab.id);
              }}
              role="tab"
              tabIndex={active ? 0 : -1}
              aria-selected={active}
              id={`browser-tab-${tab.id}`}
              data-testid="browser-tab"
              data-tab-id={tab.id}
              data-active={active}
              data-pinned={tab.pinned}
              data-kind={tab.kind}
              data-phase={tab.phase}
              data-dragging={draggingId === tab.id || undefined}
              data-drop={isDrop ? dropTarget?.side : undefined}
              title={tab.committedUrl ?? tab.local?.path ?? title}
              draggable={tabs.length > 1}
              className="browser-tab"
              onClick={() => activateTab(tab.id)}
              onAuxClick={(event) => {
                if (event.button === 1) {
                  event.preventDefault();
                  closeTab(tab.id);
                }
              }}
              onContextMenu={(event) => {
                event.preventDefault();
                event.stopPropagation();
                openContextMenu(tab, event.clientX, event.clientY);
              }}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing) return;
                if (event.key === "ArrowLeft" || event.key === "ArrowRight" || event.key === "Home" || event.key === "End") {
                  if (event.altKey || event.ctrlKey || event.metaKey) return;
                  event.preventDefault();
                  const targetIndex = event.key === "ArrowLeft"
                    ? Math.max(0, index - 1)
                    : event.key === "ArrowRight"
                      ? Math.min(tabs.length - 1, index + 1)
                      : event.key === "Home" ? 0 : tabs.length - 1;
                  const target = tabs[targetIndex];
                  if (!target) return;
                  activateTab(target.id, true);
                  return;
                }
                if (event.key === "Delete") {
                  event.preventDefault();
                  closeTab(tab.id);
                  return;
                }
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  activateTab(tab.id);
                  return;
                }
                if ((event.shiftKey && event.key === "F10") || event.key === "ContextMenu") {
                  event.preventDefault();
                  const rect = event.currentTarget.getBoundingClientRect();
                  openContextMenu(tab, rect.left + 8, rect.bottom - 4);
                }
              }}
              onDragStart={(event) => {
                setDraggingId(tab.id);
                event.dataTransfer.effectAllowed = "move";
                event.dataTransfer.setData("application/x-taomni-browser-tab", tab.id);
                try {
                  event.dataTransfer.setData("text/plain", tab.id);
                } catch {
                  /* some environments restrict plain text during drag */
                }
              }}
              onDragOver={(event) => {
                if (!draggingId || draggingId === tab.id) return;
                event.preventDefault();
                event.dataTransfer.dropEffect = "move";
                const rect = event.currentTarget.getBoundingClientRect();
                const side = event.clientX < rect.left + rect.width / 2 ? "before" : "after";
                if (dropTarget?.id !== tab.id || dropTarget.side !== side) setDropTarget({ id: tab.id, side });
              }}
              onDragLeave={() => {
                if (dropTarget?.id === tab.id) setDropTarget(null);
              }}
              onDrop={(event) => {
                event.preventDefault();
                event.stopPropagation();
                const dragged = draggingId ?? event.dataTransfer.getData("application/x-taomni-browser-tab");
                const currentDrop = dropTarget;
                setDraggingId(null);
                setDropTarget(null);
                if (!dragged || dragged === tab.id) return;
                const fromIndex = tabs.findIndex((item) => item.id === dragged);
                if (fromIndex < 0) return;
                let toIndex = currentDrop?.side === "after" ? index + 1 : index;
                if (fromIndex < toIndex) toIndex -= 1;
                moveTabTo(dragged, toIndex);
              }}
              onDragEnd={() => {
                setDraggingId(null);
                setDropTarget(null);
              }}
            >
              {tab.pinned && (
                <span className="browser-tab-pin" data-testid="browser-tab-pin" aria-label={t("browser.pinnedTab")}>
                  <Pin size={11} aria-hidden="true" />
                </span>
              )}
              <span className="browser-tab-icon" data-testid="browser-tab-icon" aria-hidden="true">{tabIcon(tab)}</span>
              <span className="browser-tab-title" data-testid="browser-tab-title">{title}</span>
              <button
                type="button"
                tabIndex={-1}
                className="browser-tab-close"
                data-testid="browser-tab-close"
                aria-label={t("browser.closeTab")}
                title={t("browser.closeTab")}
                onMouseDown={(event) => event.stopPropagation()}
                onClick={(event) => {
                  event.stopPropagation();
                  closeTab(tab.id);
                }}
              >
                <X size={12} aria-hidden="true" />
              </button>
            </div>
          );
        })}
      </div>
      {overflow.overflow && (
        <button
          type="button"
          className="browser-new-tab"
          data-testid="browser-tab-scroll-right"
          aria-label={t("browser.scrollTabsRight")}
          title={t("browser.scrollTabsRight")}
          disabled={overflow.atEnd}
          onClick={() => scrollBy("right")}
        >
          <ChevronRight size={15} aria-hidden="true" />
        </button>
      )}
      <button
        type="button"
        className="browser-new-tab"
        data-testid="browser-new-tab"
        aria-label={t("browser.newTab")}
        title={`${t("browser.newTab")} (${mod("T")})`}
        onClick={() => void executeBrowserCommand("newTab", { source: "tab-strip" })}
      >
        <Plus size={16} aria-hidden="true" />
      </button>
      <span className="browser-tab-strip-spacer" />
      <div className="browser-tab-strip-tools">
        {windowKind === "main" ? (
          <button
            type="button"
            className="browser-reattach-btn"
            data-testid="browser-move-group"
            data-preparing={transfer?.direction === "detached" || undefined}
            disabled={tabs.length === 0 || transfer !== null}
            title={t("browser.moveGroupHint")}
            onClick={() => void executeBrowserCommand("moveGroup", { source: "tab-strip" })}
          >
            <AppWindow size={14} aria-hidden="true" />
            <span>{t("browser.moveGroup")}</span>
          </button>
        ) : (
          <button
            type="button"
            className="browser-reattach-btn"
            data-testid="browser-reattach"
            data-preparing={transfer?.direction === "main" || undefined}
            disabled={tabs.length === 0 || transfer !== null}
            title={t("browser.reattachHint")}
            onClick={() => void executeBrowserCommand("reattach", { source: "tab-strip" })}
          >
            <ArrowLeftRight size={14} aria-hidden="true" />
            <span>{t("browser.reattach")}</span>
          </button>
        )}
      </div>
      {menu && menuTab && (
        <ContextMenu
          items={buildMenuItems(menuTab)}
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          testId="browser-tab-menu"
          ariaLabel={t("browser.tabsLabel")}
        />
      )}
    </div>
  );
}
