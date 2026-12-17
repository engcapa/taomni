import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowUpRight, History as HistoryIcon, Search, Trash2 } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserHistoryEntry } from "../../lib/ipc/browser";
import { displayHost, hostLabel } from "../../lib/browser/url";
import {
  applyBrowserAction,
  readBrowserHistory,
  useBrowserStore,
} from "../../stores/browserStore";
import { Button } from "../ui/Button";
import { formatClock, historyDayKey, historyDayLabel } from "./browserUi";
import { onBrowserLibraryChange } from "./bookmarks";

export interface BrowserHistoryPanelProps {
  onOpenUrl: (url: string, target: "new" | "current") => void;
}

interface HistoryGroup {
  key: string;
  label: string;
  entries: BrowserHistoryEntry[];
}

const GROUP_ORDER = ["today", "yesterday", "earlier"] as const;

function buildGroups(entries: BrowserHistoryEntry[]): HistoryGroup[] {
  const buckets = new Map<string, BrowserHistoryEntry[]>();
  for (const entry of entries) {
    const day = historyDayKey(entry.visitedAt);
    const list = buckets.get(day) ?? [];
    list.push(entry);
    buckets.set(day, list);
  }
  const groups: HistoryGroup[] = [];
  for (const key of GROUP_ORDER) {
    const list = buckets.get(key);
    if (!list || list.length === 0) continue;
    if (key === "today" || key === "yesterday") {
      groups.push({ key, label: key, entries: list });
    } else {
      const byDate = new Map<string, BrowserHistoryEntry[]>();
      for (const entry of list) {
        const stamp = historyDayLabel(entry.visitedAt);
        const bucket = byDate.get(stamp) ?? [];
        bucket.push(entry);
        byDate.set(stamp, bucket);
      }
      for (const [stamp, bucket] of byDate) {
        groups.push({ key: `date-${stamp}`, label: stamp, entries: bucket });
      }
    }
  }
  return groups;
}

export function BrowserHistoryPanel({ onOpenUrl }: BrowserHistoryPanelProps) {
  const t = useT();
  const [entries, setEntries] = useState<BrowserHistoryEntry[]>([]);
  const [sites, setSites] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [site, setSite] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [nextCursor, setNextCursor] = useState<string | undefined>(undefined);
  const [loadingMore, setLoadingMore] = useState(false);
  const [removingId, setRemovingId] = useState<string | null>(null);
  const [opError, setOpError] = useState(false);
  const seq = useRef(0);

  const load = useCallback(async (options: { append?: boolean; cursor?: string } = {}) => {
    const current = ++seq.current;
    if (!options.append) setLoading(true);
    else setLoadingMore(true);
    try {
      const page = await readBrowserHistory({
        ...(query.trim() ? { query: query.trim() } : {}),
        ...(site ? { site } : {}),
        ...(options.cursor ? { cursor: options.cursor } : {}),
        limit: 50,
      });
      if (current !== seq.current) return;
      setEntries((existing) => (options.append ? [...existing, ...page.entries] : page.entries));
      setNextCursor(page.nextCursor);
      setError(false);
      setOpError(false);
    } catch {
      if (current !== seq.current) return;
      setError(true);
    } finally {
      if (current === seq.current) {
        setLoading(false);
        setLoadingMore(false);
      }
    }
  }, [query, site]);

  // Site filter options come from a local unfiltered read.
  const loadSites = useCallback(async () => {
    try {
      const page = await readBrowserHistory({ limit: 200 });
      const hosts = Array.from(new Set(page.entries.map((entry) => displayHost(entry.url)).filter(Boolean))).sort();
      setSites(hosts);
    } catch {
      setSites([]);
    }
  }, []);

  useEffect(() => {
    void loadSites();
    return onBrowserLibraryChange(() => {
      void loadSites();
      void load();
    });
  }, [load, loadSites]);

  useEffect(() => {
    const timer = window.setTimeout(() => void load(), query.trim() ? 140 : 0);
    return () => window.clearTimeout(timer);
  }, [load, query]);

  const groups = useMemo(() => buildGroups(entries), [entries]);
  const hasFilter = !!query.trim() || !!site;

  const removeEntry = async (entry: BrowserHistoryEntry) => {
    if (removingId) return;
    setRemovingId(entry.id);
    setOpError(false);
    const previous = entries;
    setEntries((current) => current.filter((item) => item.id !== entry.id));
    try {
      await applyBrowserAction({ type: "history.remove", id: entry.id });
    } catch {
      setEntries(previous);
      setOpError(true);
    } finally {
      setRemovingId(null);
    }
  };

  const groupLabel = (group: HistoryGroup): string => {
    if (group.label === "today") return t("browser.historyDateToday");
    if (group.label === "yesterday") return t("browser.historyDateYesterday");
    return group.label;
  };

  return (
    <>
      <div className="browser-history-tools">
        <div className="browser-history-search">
          <Search size={14} aria-hidden="true" />
          <input
            type="search"
            data-testid="browser-history-search"
            aria-label={t("browser.historySearchLabel")}
            placeholder={t("browser.historySearchPlaceholder")}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
          <select
            className="browser-select"
            data-testid="browser-history-site"
            aria-label={t("browser.historySiteFilter")}
            value={site}
            onChange={(event) => setSite(event.target.value)}
          >
            <option value="">{t("browser.historyAllSites")}</option>
            {sites.map((host) => <option key={host} value={host}>{host}</option>)}
          </select>
        </div>
        <div className="browser-download-actions">
          <Button data-testid="browser-history-clear" onClick={() => useBrowserStore.getState().setClearDialogOpen(true)}>
            <Trash2 className="mr-1 size-3.5" aria-hidden="true" />
            {t("browser.historyClear")}
          </Button>
        </div>
      </div>

      {error && (
        <div className="browser-panel-error" role="alert" data-testid="browser-history-error">
          <span>{t("browser.panelLoadFailed")}</span>
          <Button data-testid="browser-history-retry" onClick={() => void load()}>{t("browser.panelRetry")}</Button>
        </div>
      )}
      {opError && (
        <div className="browser-panel-error" role="alert" data-testid="browser-history-op-error">
          <span>{t("browser.historyClearFailed")}</span>
          <Button data-testid="browser-history-retry" onClick={() => void load()}>{t("browser.panelRetry")}</Button>
        </div>
      )}

      {loading && entries.length === 0 ? (
        <div className="browser-panel-empty" role="status" data-testid="browser-history-loading">{t("browser.historyLoading")}</div>
      ) : entries.length === 0 ? (
        <div className="browser-panel-empty" data-testid="browser-history-empty">
          <HistoryIcon size={26} aria-hidden="true" />
          <strong>{t("browser.historyPanelEmpty")}</strong>
          <span>{hasFilter ? t("browser.historyPanelEmpty") : t("browser.historyPanelEmptyHint")}</span>
        </div>
      ) : (
        <div data-testid="browser-history-list">
          {groups.map((group) => (
            <section key={group.key} className="browser-history-group" data-testid="browser-history-group" data-group={group.key}>
              <h4 className="browser-history-group-title">{groupLabel(group)}</h4>
              {group.entries.map((entry) => (
                <div key={entry.id} className="browser-list-row" data-testid="browser-history-row" data-entry-id={entry.id} data-url={entry.url}>
                  <button
                    type="button"
                    className="browser-list-main"
                    data-testid="browser-history-open"
                    title={entry.url}
                    onClick={() => onOpenUrl(entry.url, "new")}
                  >
                    <span className="browser-list-title">{entry.title || hostLabel(entry.url)}</span>
                    <span className="browser-list-sub" dir="ltr">{hostLabel(entry.url)} · {formatClock(entry.visitedAt)}</span>
                  </button>
                  <div className="browser-list-actions">
                    <button
                      type="button"
                      className="browser-icon-btn"
                      data-testid="browser-history-open-current"
                      aria-label={`${t("browser.historyOpenInCurrentTab")} ${entry.title || entry.url}`}
                      title={t("browser.historyOpenInCurrentTab")}
                      onClick={() => onOpenUrl(entry.url, "current")}
                    >
                      <ArrowUpRight size={14} aria-hidden="true" />
                    </button>
                    <button
                      type="button"
                      className="browser-icon-btn"
                      data-testid="browser-history-remove"
                      aria-label={`${t("browser.historyRemove")} ${entry.title || entry.url}`}
                      title={t("browser.historyRemove")}
                      disabled={removingId === entry.id}
                      onClick={() => void removeEntry(entry)}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </button>
                  </div>
                </div>
              ))}
            </section>
          ))}
          {nextCursor && (
            <div className="browser-download-actions">
              <Button data-testid="browser-history-more" busy={loadingMore} onClick={() => void load({ append: true, cursor: nextCursor })}>
                {t("browser.historyLoadMore")}
              </Button>
            </div>
          )}
        </div>
      )}
      <p className="browser-panel-note" data-testid="browser-history-retention">{t("browser.historyRetention")}</p>
    </>
  );
}
