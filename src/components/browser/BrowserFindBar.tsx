import { useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserTab } from "../../lib/ipc/browser";
import { runBrowserAction, useBrowserStore } from "../../stores/browserStore";
import { findSummary } from "./browserUi";

export interface BrowserFindBarProps {
  tab: BrowserTab;
  onClose: () => void;
}

/**
 * In-page find bar. Results arrive through `browser://change` kind `find`; the
 * bar only renders state for the active tab/navigation and clears on close.
 */
export function BrowserFindBar({ tab, onClose }: BrowserFindBarProps) {
  const t = useT();
  const find = useBrowserStore((s) => s.find);
  const [query, setQuery] = useState(find?.tabId === tab.id ? (find.query ?? "") : "");
  const inputRef = useRef<HTMLInputElement>(null);
  const lastNavRef = useRef(`${tab.id}:${tab.navId}`);
  const findTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearFindTimer = () => {
    if (findTimerRef.current !== null) {
      clearTimeout(findTimerRef.current);
      findTimerRef.current = null;
    }
  };

  useEffect(() => {
    const nav = `${tab.id}:${tab.navId}`;
    if (lastNavRef.current !== nav) {
      lastNavRef.current = nav;
      clearFindTimer();
      setQuery("");
    }
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [tab.id, tab.navId]);

  useEffect(() => clearFindTimer, []);

  const applyFind = (text: string, direction?: "next" | "previous") => {
    clearFindTimer();
    if (!text) {
      void runBrowserAction({ type: "find", tabId: tab.id, clear: true });
      return;
    }
    void runBrowserAction({ type: "find", tabId: tab.id, text, ...(direction ? { direction } : {}) });
  };

  // WebKit's find controller reports results asynchronously and does not tag
  // them with the query that produced them. Debounce typed queries so an
  // intermediate prefix (e.g. "Page " with zero matches) cannot overwrite the
  // final query's count.
  const scheduleFind = (text: string) => {
    clearFindTimer();
    if (!text) {
      applyFind("");
      return;
    }
    findTimerRef.current = setTimeout(() => {
      findTimerRef.current = null;
      applyFind(text);
    }, 150);
  };

  const step = (direction: "next" | "previous") => {
    if (!query) return;
    applyFind(query, direction);
    inputRef.current?.focus();
  };

  const close = () => {
    clearFindTimer();
    void runBrowserAction({ type: "find", tabId: tab.id, clear: true });
    onClose();
  };

  const current = find && find.tabId === tab.id && find.navId === tab.navId ? find : null;
  const summary = current ? findSummary(current, t) : "";
  const empty = !!current && !current.failed && current.matches <= 0 && current.current <= 0;

  return (
    <div className="browser-find" data-testid="browser-find" role="search" aria-label={t("browser.findLabel")}>
      <input
        ref={inputRef}
        data-testid="browser-find-input"
        type="text"
        value={query}
        placeholder={t("browser.findPlaceholder")}
        aria-label={t("browser.findLabel")}
        aria-controls="browser-find-count"
        onChange={(event) => {
          const value = event.target.value;
          setQuery(value);
          scheduleFind(value);
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Enter") {
            event.preventDefault();
            event.stopPropagation();
            step(event.shiftKey ? "previous" : "next");
          } else if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            close();
          }
        }}
      />
      <span
        id="browser-find-count"
        className="browser-find-count"
        data-testid="browser-find-count"
        data-empty={empty || undefined}
        role="status"
        aria-live="polite"
      >
        {summary}
      </span>
      <button
        type="button"
        className="browser-icon-btn"
        data-testid="browser-find-previous"
        aria-label={t("browser.findPrevious")}
        title={t("browser.findPrevious")}
        disabled={!query}
        onClick={() => step("previous")}
      >
        <ChevronUp size={15} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="browser-icon-btn"
        data-testid="browser-find-next"
        aria-label={t("browser.findNext")}
        title={t("browser.findNext")}
        disabled={!query}
        onClick={() => step("next")}
      >
        <ChevronDown size={15} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="browser-icon-btn"
        data-testid="browser-find-close"
        aria-label={t("browser.findClose")}
        title={t("browser.findClose")}
        onClick={close}
      >
        <X size={15} aria-hidden="true" />
      </button>
    </div>
  );
}
