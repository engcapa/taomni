import { draftLocation, sameDraftLocation } from "../../lib/browser/addressHandoffOwnership";
import { reconcileAddressDraft } from "../../lib/browser/addressDrafts";
import { scheduleBlankTabFocus } from "./blankTabFocus";
import { BrowserSiteInfo } from "./BrowserSiteInfo";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Bookmark as BookmarkIcon, History as HistoryIcon, Search, ShieldAlert } from "lucide-react";
import { useT } from "../../lib/i18n";
import {
  classifyAddressInput,
  DEFAULT_SEARCH_TEMPLATE,
  hostLabel,
  isInsecureHttp,
  knownSearchEngine,
  normalizeUrlKey,
  type AddressErrorReason,
} from "../../lib/browser/url";
import type { BrowserBookmark, BrowserTab } from "../../lib/ipc/browser";
import {
  readBrowserBookmarks,
  readBrowserHistory,
  readBrowserPreferences,
  useBrowserStore,
} from "../../stores/browserStore";
import { BROWSER_PREFERENCES_CHANGED_EVENT } from "../../lib/settingsNavigation";
import { onBrowserLibraryChange } from "./bookmarks";
import { onBrowserUiEvent } from "./browserCommands";
import { useAddressSubmission } from "./useAddressSubmission";

export interface BrowserAddressBarProps {
  tab: BrowserTab;
  compact?: boolean;
}

interface AddressSuggestion {
  kind: "bookmark" | "history";
  title: string;
  url: string;
}

const STRONG_INVALID_REASONS = new Set<AddressErrorReason>([
  "file-path", "unsupported-scheme", "credentials", "control", "too-long", "reserved-address",
]);

function engineLabel(template: string, t: ReturnType<typeof useT>): string {
  switch (knownSearchEngine(template)) {
    case "bing": return t("browserSettings.searchEngineBing");
    case "google": return t("browserSettings.searchEngineGoogle");
    case "duckduckgo": return t("browserSettings.searchEngineDuckDuckGo");
    default: return t("browserSettings.searchEngineCustom");
  }
}

/**
 * Address bar with draft/pending/committed state machine (design §3.1):
 * - unedited display prefers `pendingUrl ?? committedUrl`;
 * - edits are never overwritten by redirect/title events;
 * - blur restores the committed/pending address and keeps the draft per tab;
 * - Esc peels IME → suggestions → revert edit, one layer at a time;
 * - suggestions come only from local bookmarks and history.
 */
export function BrowserAddressBar({ tab, compact = false }: BrowserAddressBarProps) {
  const t = useT();
  const tabId = tab.id;
  const displayValue = tab.pendingUrl ?? tab.committedUrl ?? "";
  const storedDraft = useBrowserStore((s) => s.addressDrafts[tabId]);
  const ownerAtRender = draftLocation(useBrowserStore.getState());
  const inputRef = useRef<HTMLInputElement>(null);
  const composingRef = useRef(false);
  const leaseId = useBrowserStore((s) => s.leaseId);
  const pendingSelectRef = useRef(false);
  const selectionFrame = useRef<number | null>(null);
  const cancelSelection = useCallback(() => {
    if (selectionFrame.current !== null) cancelAnimationFrame(selectionFrame.current);
    selectionFrame.current = null;
    pendingSelectRef.current = false;
  }, []);
  useEffect(() => cancelSelection, [cancelSelection, tabId]);
  const [focused, setFocused] = useState(false);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<AddressErrorReason | null>(null);
  const [mutedLiveError, setMutedLiveError] = useState(false);
  const [searchTemplate, setSearchTemplate] = useState(DEFAULT_SEARCH_TEMPLATE);
  const [bookmarks, setBookmarks] = useState<BrowserBookmark[]>([]);
  const [history, setHistory] = useState<{ title: string; url: string }[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(-1);
  const [suggestionsOpen, setSuggestionsOpen] = useState(false);
  const historySeq = useRef(0);
  const lastAutoFocusRef = useRef<string | null>(null);

  const decision = useMemo(
    () => (draft.trim() ? classifyAddressInput(draft, searchTemplate) : null),
    [draft, searchTemplate],
  );
  const wouldSearch = decision?.kind === "search";
  const liveError = error
    ?? (!mutedLiveError && draft.trim() && decision?.kind === "error" && STRONG_INVALID_REASONS.has(decision.reason) ? decision.reason : null);

  const suggestions = useMemo<AddressSuggestion[]>(() => {
    const query = draft.trim().toLowerCase();
    if (!query) return [];
    const bookmarkMatches: AddressSuggestion[] = bookmarks
      .filter((item) => item.title.toLowerCase().includes(query) || item.url.toLowerCase().includes(query))
      .slice(0, 5)
      .map((item) => ({ kind: "bookmark", title: item.title, url: item.url }));
    const seen = new Set(bookmarkMatches.map((item) => normalizeUrlKey(item.url) ?? item.url));
    const historyMatches: AddressSuggestion[] = history
      .filter((item) => item.title.toLowerCase().includes(query) || item.url.toLowerCase().includes(query))
      .filter((item) => {
        const key = normalizeUrlKey(item.url) ?? item.url;
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
      })
      .slice(0, 5)
      .map((item) => ({ kind: "history", title: item.title || hostLabel(item.url), url: item.url }));
    return [...bookmarkMatches, ...historyMatches];
  }, [bookmarks, draft, history]);

  const showSuggestions = focused && suggestionsOpen && !!draft.trim() && !liveError && (suggestions.length > 0 || wouldSearch);
  const showError = !!liveError;

  // Local search engine preference (no network); refresh on preference events.
  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      const prefs = await readBrowserPreferences().catch(() => null);
      if (!cancelled && prefs) setSearchTemplate(prefs.searchTemplate);
    };
    void load();
    const onPrefs = () => void load();
    window.addEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, onPrefs);
    return () => {
      cancelled = true;
      window.removeEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, onPrefs);
    };
  }, []);

  // Bookmark cache for local suggestions.
  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      const items = await readBrowserBookmarks().catch(() => []);
      if (!cancelled) setBookmarks(items);
    };
    void load();
    return onBrowserLibraryChange(() => void load());
  }, []);

  // Local history lookup (debounced); stale responses are dropped by sequence.
  useEffect(() => {
    if (!focused) return undefined;
    const query = draft.trim();
    const seq = ++historySeq.current;
    if (!query) {
      setHistory([]);
      return undefined;
    }
    const timer = window.setTimeout(() => {
      void readBrowserHistory({ query, limit: 6 })
        .then((page) => {
          if (seq === historySeq.current) setHistory(page.entries.map((entry) => ({ title: entry.title, url: entry.url })));
        })
        .catch(() => {
          if (seq === historySeq.current) setHistory([]);
        });
    }, 110);
    return () => window.clearTimeout(timer);
  }, [draft, focused]);

  // Reset the old edit at the ownership boundary, not the actual DOM focus.
  // Reattach can reuse an already-focused input without another focus event.
  // In that case initialize from the current owner's draft (or its display
  // address); the late-handoff effect below can still adopt an incoming draft.
  useEffect(() => {
    const hasInputFocus = inputRef.current !== null && document.activeElement === inputRef.current;
    setFocused(hasInputFocus);
    setDraft(hasInputFocus ? useBrowserStore.getState().addressDrafts[tabId] ?? displayValue : "");
    setError(null);
    setSelectedIndex(-1);
    setSuggestionsOpen(false);
  }, [tabId, leaseId]);

  useEffect(() => {
    if (focused) void reconcileAddressDraft(useBrowserStore.getState, tabId);
  }, [focused, tabId, leaseId]);

  // A blank tab can take focus before the source has settled the transfer.
  // Only adopt a late handoff when the user has not started editing.
  useEffect(() => {
    if (focused && storedDraft !== undefined && draft === displayValue && !composingRef.current) {
      setDraft(storedDraft);
    }
  }, [focused, storedDraft, draft, displayValue]);

  const beginEdit = useCallback((selectAll: boolean) => {
    const initial = storedDraft ?? displayValue;
    setDraft(initial);
    setError(null);
    setMutedLiveError(false);
    setSelectedIndex(-1);
    setSuggestionsOpen(true);
    if (selectAll) {
      // The location command has already focused this input.
      // A delayed select must never replace text the user just entered.
      if (document.activeElement === inputRef.current && !composingRef.current) {
        inputRef.current?.select();
      }
    }
  }, [displayValue, storedDraft]);

  // New/blank tab auto-focuses the address bar (design §3.1).
  useEffect(() => {
    if (tab.kind !== "web" || tab.phase !== "blank") return;
    if (useBrowserStore.getState().bookmarkDialog || useBrowserStore.getState().clearDialogOpen) return;
    const key = `${tab.id}:${tab.navId}`;
    if (lastAutoFocusRef.current === key) return;
    lastAutoFocusRef.current = key;
    return scheduleBlankTabFocus(inputRef.current, () => {
      pendingSelectRef.current = true;
      inputRef.current?.focus();
    });
  }, [tab.id, tab.kind, tab.navId, tab.phase]);

  // Ctrl/Cmd+L and toolbar focus route.
  useEffect(() => {
    const stop = onBrowserUiEvent((event) => {
      if (event.type !== "location") return;
      if (document.activeElement !== inputRef.current) {
        pendingSelectRef.current = true;
        inputRef.current?.focus();
        beginEdit(true);
      } else {
        inputRef.current?.select();
      }
    });
    return stop;
  }, [beginEdit]);

  const closeSuggestions = () => {
    setSelectedIndex(-1);
    setSuggestionsOpen(false);
  };

  const finishEditing = () => {
    setFocused(false);
    setDraft("");
    setError(null);
    setSelectedIndex(-1);
    setSuggestionsOpen(false);
  };

  const navigation = useAddressSubmission(tab, inputRef, finishEditing);
  const submitStatus = navigation.phase === "unconfirmed" || navigation.phase === "not-started";
  const navigateTo = (url: string, text = draft) => {
    closeSuggestions();
    void navigation.submit(url, text);
  };

  const submit = () => {
    if (!draft.trim()) {
      setError("empty");
      return;
    }
    const result = classifyAddressInput(draft, searchTemplate);
    if (result.kind === "error") {
      setError(result.reason);
      return;
    }
    navigateTo(result.url);
  };

  const chooseSuggestion = (index: number) => {
    const item = suggestions[index];
    if (!item) return;
    setDraft(item.url);
    navigateTo(item.url, item.url);
  };

  const onEsc = (event: React.KeyboardEvent<HTMLInputElement>): boolean => {
    if (composingRef.current || event.nativeEvent.isComposing || event.keyCode === 229) return false;
    if (navigation.phase !== "idle") {
      event.preventDefault();
      event.stopPropagation();
      navigation.invalidate();
      return true;
    }
    if (showSuggestions) {
      event.preventDefault();
      event.stopPropagation();
      closeSuggestions();
      return true;
    }
    if (liveError) {
      event.preventDefault();
      event.stopPropagation();
      setError(null);
      setMutedLiveError(true);
      return true;
    }
    if (draft !== displayValue) {
      event.preventDefault();
      event.stopPropagation();
      setDraft(displayValue);
      setError(null);
      setSelectedIndex(-1);
      useBrowserStore.getState().setAddressDraft(tabId, null);
      return true;
    }
    return false;
  };

  const activeOptionId = selectedIndex >= 0 ? `browser-address-option-${selectedIndex}` : undefined;

  return (
    <div className="browser-address-shell" data-invalid={showError || undefined}>
      <BrowserSiteInfo tab={tab}/>
      <input
        ref={inputRef}
        className="browser-address-input"
        data-testid="browser-address"
        type="text"
        role="combobox"
        aria-label={t("browser.addressLabel")}
        aria-expanded={showSuggestions}
        aria-controls="browser-address-suggestions"
        aria-autocomplete="list"
        aria-activedescendant={activeOptionId}
        aria-invalid={showError || undefined}
        aria-busy={navigation.phase === "pending" || undefined}
        aria-describedby={showError ? "browser-address-error" : submitStatus ? "browser-address-submit-status" : undefined}
        spellCheck={false}
        autoComplete="off"
        placeholder={t("browser.addressPlaceholder")}
        value={focused ? draft : displayValue}
        onChange={(event) => {
          navigation.invalidate();
          cancelSelection();
          const value = event.target.value;
          setDraft(value);
          setError(null);
          setMutedLiveError(false);
          setSelectedIndex(-1);
          setSuggestionsOpen(true);
          useBrowserStore.getState().setAddressDraft(tabId, value);
          if (value.trim()) navigation.claimOnEdit();
        }}
        onCompositionStart={() => { navigation.invalidate(); cancelSelection(); composingRef.current = true; }}
        onCompositionEnd={() => { composingRef.current = false; }}
        onFocus={() => {
          if (focused) return;
          setFocused(true);
          setDraft(storedDraft ?? displayValue);
          setError(null);
          setMutedLiveError(false);
          setSelectedIndex(-1);
          setSuggestionsOpen(true);
          if (pendingSelectRef.current) {
            pendingSelectRef.current = false;
            selectionFrame.current = requestAnimationFrame(() => {
              selectionFrame.current = null;
              if (document.activeElement === inputRef.current && !composingRef.current) {
                inputRef.current?.select();
              }
            });
          }
        }}
        onBlur={() => {
          cancelSelection();
          if (navigation.committing.current) return;
          navigation.invalidate();
          if (focused) {
            const value = draft;
            const dirty = !!value.trim() && value !== displayValue;
            const live = useBrowserStore.getState();
            const latest = live.addressDrafts[tabId];
            // The native return may have written a newer draft before React
            // renders it. A focus change is not a user edit or ownership claim.
            if (sameDraftLocation(ownerAtRender, live) && latest === storedDraft
              && (dirty || latest === value) && (dirty ? value : undefined) !== latest) {
              live.setAddressDraft(tabId, dirty ? value : null);
            }
          }
          setFocused(false);
          setError(null);
          setSelectedIndex(-1);
          setSuggestionsOpen(false);
        }}
        onKeyDown={(event) => {
          if (composingRef.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Escape") {
            onEsc(event);
            return;
          }
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            const options = suggestions.length;
            if (options === 0 || !showSuggestions) return;
            event.preventDefault();
            if (event.key === "ArrowDown") {
              setSelectedIndex((current) => (current + 1 >= options ? 0 : current + 1));
            } else {
              setSelectedIndex((current) => (current <= 0 ? options - 1 : current - 1));
            }
            return;
          }
          if (event.key === "Enter") {
            event.preventDefault();
            event.stopPropagation();
            if (event.repeat) return;
            if (showSuggestions && selectedIndex >= 0 && suggestions[selectedIndex]) {
              chooseSuggestion(selectedIndex);
            } else {
              submit();
            }
          }
        }}
        onClick={() => {
          // A plain click keeps the caret; Ctrl/Cmd+L selects the whole address.
          // The input can already hold DOM focus while React still considers it
          // unfocused (e.g. after closing the active tab restores focus), so
          // clicking must enter the editing state explicitly.
          if (!focused) {
            setFocused(true);
            beginEdit(false);
          }
        }}
      />
      {isInsecureHttp(displayValue) && (
        <span className="browser-address-insecure" data-testid="browser-http-insecure" title={t("browser.addressInsecure")}>
          <ShieldAlert size={12} aria-hidden="true" />
          {t("browser.addressInsecure")}
        </span>
      )}
      {!compact && (
        <span className="browser-address-engine" data-testid="browser-search-engine">
          {engineLabel(searchTemplate, t)}
        </span>
      )}
      {submitStatus && !showError && (
        <div className="browser-address-error" id="browser-address-submit-status" data-testid="browser-address-submit-status" data-state={navigation.phase} role="status">
          {t(navigation.phase === "not-started" ? "browser.navigationNotStarted" : "browser.navigationUnconfirmed")}
        </div>
      )}
      {showError && (
        <div className="browser-address-error" id="browser-address-error" data-testid="browser-address-error" role="alert">
          {t(`browser.addressError.${liveError}`)}
        </div>
      )}
      {showSuggestions && (
        <div
          className="browser-address-suggestions"
          id="browser-address-suggestions"
          data-testid="browser-address-suggestions"
          role="listbox"
          aria-label={t("browser.addressSuggestionsLabel")}
        >
          {suggestions.map((item, index) => (
            <button
              key={`${item.kind}-${item.url}-${index}`}
              id={`browser-address-option-${index}`}
              type="button"
              role="option"
              aria-selected={selectedIndex === index}
              className="browser-address-suggestion"
              data-testid="browser-address-suggestion"
              data-kind={item.kind}
              data-active={selectedIndex === index || undefined}
              onMouseDown={(event) => event.preventDefault()}
              onMouseEnter={() => setSelectedIndex(index)}
              onClick={() => chooseSuggestion(index)}
            >
              {item.kind === "bookmark"
                ? <BookmarkIcon size={14} aria-hidden="true" />
                : <HistoryIcon size={14} aria-hidden="true" />}
              <span className="browser-address-suggestion-kind">
                {t(item.kind === "bookmark" ? "browser.addressSuggestionBookmark" : "browser.addressSuggestionHistory")}
              </span>
              <span className="browser-address-suggestion-title">{item.title}</span>
              <span className="browser-address-suggestion-url">{hostLabel(item.url)}</span>
            </button>
          ))}
          {suggestions.length === 0 && !wouldSearch && (
            <div className="browser-address-suggestion-kind" data-testid="browser-address-no-suggestions">
              {t("browser.addressNoSuggestions")}
            </div>
          )}
          {wouldSearch && (
            <div className="browser-address-suggestion-search" data-testid="browser-address-search-hint">
              <Search size={14} aria-hidden="true" />
              <span>{t("browser.addressSearchWith", { engine: engineLabel(searchTemplate, t) })}</span>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

