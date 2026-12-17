import { useMemo } from "react";
import { FlaskConical, Info } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserTab } from "../../lib/ipc/browser";
import { resolveStubHref, resolveStubPage, type StubAnchor } from "../../lib/browser/stubPage";
import { runBrowserAction } from "../../stores/browserStore";

/**
 * Simulated page rendered in browser mode (no native WebView exists there).
 * It mirrors the QA `browser_site` fixture structure (`browser-site-*`) so the
 * same YAML steps can assert navigation/search/anchor results in both modes.
 * This is explicitly labelled as a simulation and never claims native evidence.
 */
export function BrowserStubPage({ tab }: { tab: BrowserTab }) {
  const t = useT();
  const url = tab.committedUrl ?? tab.pendingUrl ?? "";
  const page = useMemo(() => resolveStubPage(url), [url]);
  const tabId = tab.id;

  const followAnchor = (anchor: StubAnchor, event: React.MouseEvent) => {
    event.preventDefault();
    const target = resolveStubHref(url, anchor.href);
    if (anchor.newTab) {
      void runBrowserAction({ type: "create", url: target, active: true });
    } else {
      void runBrowserAction({ type: "navigate", tabId, url: target });
    }
  };

  return (
    <div className="browser-stub-page" data-testid="browser-stub-page" data-stub-kind={page.kind}>
      <div className="browser-stub-banner" data-testid="browser-stub-banner">
        <FlaskConical size={14} aria-hidden="true" />
        <strong>{t("browser.stubPage.badge")}</strong>
        <span>{t("browser.stubPage.note")}</span>
      </div>
      <div data-testid={page.testid}>
        <h1 data-testid="browser-site-heading">{page.notFound ? t("browser.stubPage.notFoundTitle") : page.heading}</h1>
        {page.kind === "search" && (
          <>
            <p className="browser-stub-meta">{t("browser.stubPage.queryLabel")}</p>
            <p className="browser-stub-echo" data-testid="browser-site-search-echo">{page.query ?? ""}</p>
            {!page.query && <p className="browser-stub-meta">{t("browser.stubPage.searchEmpty")}</p>}
          </>
        )}
        {page.notFound && <p data-testid="browser-stub-not-found">{t("browser.stubPage.notFoundBody")}</p>}
        {!page.notFound && page.kind !== "search" && (
          <p className="browser-stub-meta" data-testid="browser-stub-body">{t("browser.stubPage.body")}</p>
        )}
        {page.anchors.length > 0 && (
          <div className="browser-stub-links">
            {page.anchors.map((anchor) => (
              <a
                key={anchor.testId}
                href={resolveStubHref(url, anchor.href)}
                data-testid={anchor.testId}
                data-download={anchor.download ? "true" : undefined}
                onClick={(event) => followAnchor(anchor, event)}
              >
                {anchor.label}
              </a>
            ))}
          </div>
        )}
        {page.anchors.length === 0 && page.kind !== "search" && (
          <div className="browser-stub-actions">
            <a
              href={resolveStubHref(url, "/")}
              data-testid="browser-stub-home-link"
              onClick={(event) => {
                event.preventDefault();
                void runBrowserAction({ type: "navigate", tabId, url: resolveStubHref(url, "/") });
              }}
            >
              {t("browser.stubPage.title")}
            </a>
          </div>
        )}
        <p className="browser-stub-meta">
          {t("browser.stubPage.urlLabel")}: <bdi dir="ltr" data-testid="browser-stub-url">{page.url}</bdi>
        </p>
        <p className="browser-stub-meta">
          {t("browser.stubPage.originLabel")}: <bdi dir="ltr" data-testid="browser-stub-origin">{page.host}</bdi>
        </p>
        {page.insecure && (
          <p className="browser-stub-insecure" data-testid="browser-stub-insecure">
            <Info className="mr-1 inline size-3.5" aria-hidden="true" />
            {t("browser.stubPage.insecureNote")}
          </p>
        )}
      </div>
    </div>
  );
}
