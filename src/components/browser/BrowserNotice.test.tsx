import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { BrowserNoticeStack } from "./BrowserNotice";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";

const mocks = vi.hoisted(() => ({
  execute: vi.fn(async () => true),
}));

vi.mock("./browserCommands", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./browserCommands")>();
  return { ...actual, executeBrowserCommand: mocks.execute };
});

afterEach(() => {
  cleanup();
  mocks.execute.mockReset();
});

describe("BrowserNoticeStack return-to-origin action", () => {
  it("renders and dispatches open-system for rejected downloads", () => {
    resetBrowserStoreForTests();
    useBrowserStore.setState({
      status: "ready",
      notices: [
        {
          id: "notice-1",
          code: "download-unsupported",
          detailId: "auth-required",
          tabId: "tab-1",
          action: "open-system",
          createdAt: 1,
        },
      ],
    });
    render(<BrowserNoticeStack />);
    const notice = screen.getByTestId("browser-notice");
    expect(notice.getAttribute("data-notice-code")).toBe("download-unsupported");
    const action = screen.getByTestId("browser-notice-action");
    fireEvent.click(action);
    expect(mocks.execute).toHaveBeenCalledWith("openInSystem", {
      source: "notice",
      tabId: "tab-1",
    });
    expect(useBrowserStore.getState().notices).toEqual([]);
  });

  it("does not show a return-to-origin action without the notice action", () => {
    resetBrowserStoreForTests();
    useBrowserStore.setState({
      status: "ready",
      notices: [
        { id: "notice-2", code: "download-blocked", tabId: "tab-1", createdAt: 2 },
      ],
    });
    render(<BrowserNoticeStack />);
    expect(screen.queryByTestId("browser-notice-action")).toBeNull();
  });
});

describe("method-unknown new windows", () => {
  function showNotice(includeSource: boolean) {
    resetBrowserStoreForTests();
    const active = {
      id: "other", title: "Another site", kind: "web" as const, phase: "ready" as const,
      committedUrl: "https://example.org/other", pendingUrl: null, navId: 3, order: 1,
      pinned: false, canGoBack: true, canGoForward: false, zoom: 1,
    };
    const source = { ...active, id: "source", order: 0, committedUrl: "https://example.org/source" };
    useBrowserStore.setState({
      status: "ready",
      snapshot: {
        revision: 1, downloads: [], offers: [], decisions: [],
        group: { id: "g", windowLabel: "main", activeTabId: active.id, tabs: includeSource ? [source, active] : [active] },
      },
      notices: [{ id: "n", tabId: source.id, code: "new-window-unknown", createdAt: 1 }],
    });
    render(<BrowserNoticeStack />);
    return screen.getByTestId("browser-notice-action");
  }

  it("distinguishes unverified navigation from a POST and targets the original tab", () => {
    const button = showNotice(true);
    expect(screen.getByTestId("browser-notice")).toHaveTextContent("could not verify how this link opens");
    expect(mocks.execute).not.toHaveBeenCalled();
    fireEvent.click(button);
    expect(mocks.execute).toHaveBeenCalledExactlyOnceWith("openInSystem", { source: "notice", tabId: "source" });
  });

  it("leaves the notification dismissible but never substitutes the active tab for a closed source", () => {
    const button = showNotice(false);
    expect(button).toBeDisabled();
    fireEvent.click(button);
    expect(mocks.execute).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("browser-notice-dismiss"));
    expect(screen.queryByTestId("browser-notice")).toBeNull();
  });
});
