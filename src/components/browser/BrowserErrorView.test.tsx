import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { BrowserError, BrowserTab } from "../../lib/ipc/browser";
import { setLocale } from "../../lib/i18n";
import { BrowserErrorView } from "./BrowserErrorView";

function failedTab(retry: BrowserTab["retry"], error: BrowserError): BrowserTab {
  return {
    id: "tab-1",
    kind: "web",
    order: 0,
    pinned: false,
    title: "Checkout",
    committedUrl: null,
    pendingUrl: "https://example.org/checkout",
    navId: 2,
    phase: "failed",
    canGoBack: false,
    canGoForward: false,
    zoom: 1,
    error,
    retry,
  };
}

describe("BrowserErrorView retry method gating", () => {
  afterEach(() => {
    cleanup();
    document.body.innerHTML = "";
  });

  it("offers retry for a known-GET retry target", () => {
    setLocale("en");
    const retry = vi.fn();
    render(
      <BrowserErrorView
        tab={failedTab(
          { url: "https://example.org/a", method: "GET", replayable: true },
          { code: "TIMEOUT", retryable: true, detailId: "timeout" },
        )}
        retryAllowed
        onRetry={retry}
        onBack={() => {}}
        onHome={() => {}}
      />,
    );
    fireEvent.click(screen.getByTestId("browser-retry"));
    expect(retry).toHaveBeenCalledOnce();
    expect(screen.queryByTestId("browser-retry-blocked")).toBeNull();
  });

  it("hides retry for a POST target and tells the user to return to origin", () => {
    setLocale("en");
    render(
      <BrowserErrorView
        tab={failedTab(
          { url: "https://example.org/checkout", method: "POST", replayable: false },
          { code: "PROXY_FAILED", retryable: true, detailId: "route-restart" },
        )}
        retryAllowed={false}
        onRetry={() => {}}
        onBack={() => {}}
        onHome={() => {}}
      />,
    );
    expect(screen.queryByTestId("browser-retry")).toBeNull();
    expect(screen.getByTestId("browser-retry-blocked")).toHaveTextContent(
      "return to the original page and submit again",
    );
    expect(screen.getByTestId("browser-error-details")).toHaveTextContent(
      "Retry blocked: original request method POST",
    );
  });

  it("hides retry for an engine-unknown method target", () => {
    setLocale("en");
    render(
      <BrowserErrorView
        tab={failedTab(
          { url: "https://example.org/unknown", replayable: false },
          { code: "UNAVAILABLE", retryable: true, detailId: "network" },
        )}
        retryAllowed={false}
        onRetry={() => {}}
        onBack={() => {}}
        onHome={() => {}}
      />,
    );
    expect(screen.queryByTestId("browser-retry")).toBeNull();
    expect(screen.getByTestId("browser-retry-blocked")).toHaveTextContent(
      "return to the original page and submit again",
    );
    expect(screen.getByTestId("browser-error-details")).toHaveTextContent(
      "Retry blocked: original request method unknown",
    );
  });
});
