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
