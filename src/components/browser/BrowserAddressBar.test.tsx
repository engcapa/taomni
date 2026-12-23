import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { BrowserAddressBar } from "./BrowserAddressBar";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { emitBrowserUiEvent } from "./browserCommands";
import { defaultBrowserPreferences, type BrowserAction, type BrowserTab } from "../../lib/ipc/browser";

const applyMock = vi.hoisted(() => ({ apply: vi.fn() }));

vi.mock("../../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc/browser")>();
  return {
    ...actual,
    browserApply: applyMock.apply,
    browserOpen: vi.fn(),
    browserRelease: vi.fn(),
    browserSnapshot: vi.fn(),
    listenBrowserChanges: vi.fn(async () => () => undefined),
    listenBrowserOpenRequests: vi.fn(async () => () => undefined),
    listenBrowserPreferences: vi.fn(async () => () => undefined),
  };
});

const ORIGIN = "http://example.org";

function makeTab(overrides: Partial<BrowserTab> = {}): BrowserTab {
  return {
    id: "tab-1",
    kind: "web",
    order: 0,
    pinned: false,
    title: "Page A",
    committedUrl: `${ORIGIN}/a`,
    pendingUrl: null,
    navId: 2,
    phase: "ready",
    canGoBack: false,
    canGoForward: false,
    zoom: 1,
    ...overrides,
  };
}

const bookmarks = [
  { id: "bm-docs", title: "Docs guide", url: "https://docs.example.org/guide", createdAt: 1 },
  { id: "bm-other", title: "Other", url: "https://other.example.org/", createdAt: 2 },
];
const historyEntries = [
  { id: "h1", title: "History docs", url: "https://history.example.org/docs", visitedAt: Date.now() },
];

function setupStore(snapshotOverrides: Record<string, unknown> = {}): void {
  resetBrowserStoreForTests();
  useBrowserStore.setState({
    status: "ready",
    leaseId: "lease-1",
    epoch: 1,
    groupId: "group-main",
    windowLabel: "main",
    revision: 3,
    snapshot: {
      revision: 3,
      group: { id: "group-main", windowLabel: "main", activeTabId: "tab-1", tabs: [makeTab()] },
      pendingRestore: null,
      downloads: [],
      offers: [],
      decisions: [],
      ...snapshotOverrides,
    },
    addressDrafts: {},
    notices: [],
    panel: null,
    find: null,
  });
}

function actionsOf(type: string): BrowserAction[] {
  return applyMock.apply.mock.calls
    .map((call) => (call[0] as { action: BrowserAction }).action)
    .filter((action) => action.type === type);
}

describe("BrowserAddressBar", () => {
  const defaultPrefs = defaultBrowserPreferences();

  beforeEach(() => {
    applyMock.apply.mockReset();
    applyMock.apply.mockImplementation(async (args: { action: BrowserAction }) => {
      switch (args.action.type) {
        case "preferences.read":
          return { accepted: true, revision: 3, result: { ...defaultPrefs, searchTemplate: "https://www.google.com/search?q={query}" } };
        case "library.read":
          return { accepted: true, revision: 3, result: { bookmarks } };
        case "history.read":
          return { accepted: true, revision: 3, result: { entries: historyEntries } };
        default:
          return { accepted: true, revision: 3 };
      }
    });
    setupStore();
  });

  afterEach(() => {
    cleanup();
    resetBrowserStoreForTests();
  });

  it("does not steal a menu's focus when a blank-tab autofocus frame is still queued", () => {
    const frames: FrameRequestCallback[] = [];
    const request = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
      frames.push(callback);
      return frames.length;
    });
    try {
      const blank = makeTab({ phase: "blank", committedUrl: null, navId: 0 });
      render(<><BrowserAddressBar tab={blank} /><button type="button">More actions</button>
        <div role="menu" tabIndex={-1}>Restore previous session</div></>);
      const menu = screen.getByRole("menu");
      fireEvent.click(screen.getByRole("button", { name: "More actions" }));
      menu.focus();
      expect(menu).toHaveFocus();
      expect(frames.length).toBeGreaterThan(0);
      act(() => frames.splice(0).forEach((frame) => frame(0)));
      expect(menu).toHaveFocus();
      expect(screen.getByTestId("browser-address")).not.toHaveFocus();
    } finally {
      request.mockRestore();
    }
  });

  it("keeps the caret after typing before the pending location selection frame", () => {
    vi.useFakeTimers();
    try {
      render(<BrowserAddressBar tab={makeTab()} />);
      const input = screen.getByTestId("browser-address") as HTMLInputElement;
      act(() => emitBrowserUiEvent({ type: "location" }));
      fireEvent.change(input, { target: { value: "http://localhost" } });
      act(() => vi.advanceTimersByTime(32));
      expect(input.selectionStart).toBe(input.value.length);
      expect(input.selectionEnd).toBe(input.value.length);
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows committed/pending URLs, the search engine name and an insecure badge for HTTP", async () => {
    const view = render(<BrowserAddressBar tab={makeTab({ committedUrl: "http://intranet.example:8080/a" })} />);
    await waitFor(() => expect(screen.getByTestId("browser-search-engine")).toHaveTextContent("Google"));
    const input = screen.getByTestId("browser-address");
    expect(input).toHaveValue("http://intranet.example:8080/a");
    expect(screen.getByTestId("browser-http-insecure")).toHaveTextContent("Not secure");
    // Pending target wins over the committed URL while loading.
    view.rerender(<BrowserAddressBar tab={makeTab({ committedUrl: `${ORIGIN}/a`, pendingUrl: "https://example.org/b", phase: "loading" })} />);
    expect(screen.getByTestId("browser-address")).toHaveValue("https://example.org/b");
    expect(screen.queryByTestId("browser-http-insecure")).toBeNull();
    expect(screen.getByTestId("browser-address")).toHaveAttribute("aria-label", "Address");
  });


  it("displays a transferred draft arriving after blank-tab autofocus", async () => {
    const blank = makeTab({ phase: "blank", committedUrl: null, navId: 0 });
    render(<BrowserAddressBar tab={blank} />);
    const input = screen.getByTestId("browser-address");
    await waitFor(() => expect(input).toHaveFocus());
    act(() => useBrowserStore.getState().setAddressDraft(blank.id, "draft.example/late"));
    expect(input).toHaveValue("draft.example/late");
  });

  it("claims an occupied blank placeholder on first input", async () => {
    setupStore();
    const blank = makeTab({ phase: "blank", committedUrl: null, navId: 0 });
    useBrowserStore.setState({ snapshot: {
      revision: 3,
      group: { id: "group-main", windowLabel: "main", activeTabId: "tab-1", tabs: [blank] },
      pendingRestore: null,
      downloads: [],
      offers: [],
      decisions: [],
    } });
    render(<BrowserAddressBar tab={blank} />);
    const input = screen.getByTestId("browser-address");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "draft.example" } });
    fireEvent.change(input, { target: { value: "draft.example/more" } });
    await waitFor(() => expect(actionsOf("tab.claim")).toHaveLength(1));
    expect(actionsOf("tab.claim")[0]).toMatchObject({ type: "tab.claim", tabId: "tab-1" });
  });

  it("focuses and selects the whole address on Ctrl+L, keeps an in-progress edit across URL updates, and restores the committed address on blur", async () => {
    const view = render(<BrowserAddressBar tab={makeTab()} />);
    await waitFor(() => expect(screen.getByTestId("browser-search-engine")).toHaveTextContent("Google"));
    emitBrowserUiEvent({ type: "location" });
    const input = screen.getByTestId("browser-address") as HTMLInputElement;
    await waitFor(() => expect(input).toHaveFocus());
    await waitFor(() => {
      expect(input.selectionStart).toBe(0);
      expect(input.selectionEnd).toBe(`${ORIGIN}/a`.length);
    });

    fireEvent.change(input, { target: { value: "draft text" } });
    // Redirect/title updates must not overwrite the active edit.
    view.rerender(<BrowserAddressBar tab={makeTab({ committedUrl: `${ORIGIN}/redirected`, title: "Redirected" })} />);
    expect(screen.getByTestId("browser-address")).toHaveValue("draft text");
    fireEvent.blur(input);
    expect(screen.getByTestId("browser-address")).toHaveValue(`${ORIGIN}/redirected`);
    // The unsubmitted draft is kept per tab and restored on the next edit.
    expect(useBrowserStore.getState().addressDrafts["tab-1"]).toBe("draft text");
    fireEvent.focus(input);
    expect(screen.getByTestId("browser-address")).toHaveValue("draft text");
  });

  it("peels Escape layers: suggestions, then error/undo edit, then leaves the event to the page", async () => {
    render(<BrowserAddressBar tab={makeTab()} />);
    await waitFor(() => expect(screen.getByTestId("browser-search-engine")).toHaveTextContent("Google"));
    const input = screen.getByTestId("browser-address");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "docs" } });
    await waitFor(() => expect(screen.getByTestId("browser-address-suggestions")).toBeInTheDocument());
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByTestId("browser-address-suggestions")).toBeNull();
    expect(input).toHaveValue("docs");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(input).toHaveValue(`${ORIGIN}/a`);
    expect(useBrowserStore.getState().addressDrafts["tab-1"]).toBeUndefined();

    // Invalid explicit input shows an in-place error; the first Esc clears the error.
    fireEvent.change(input, { target: { value: "javascript:alert(1)" } });
    await waitFor(() => expect(screen.getByTestId("browser-address-error")).toBeInTheDocument());
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByTestId("browser-address-error")).toBeNull();
    expect(input).toHaveValue("javascript:alert(1)");
    // Next Esc restores the committed address; a further Esc is not consumed.
    fireEvent.keyDown(input, { key: "Escape" });
    expect(input).toHaveValue(`${ORIGIN}/a`);
  });

  it("submits explicit URLs and search terms separately, encoding the query once and never searching invalid input", async () => {
    render(<BrowserAddressBar tab={makeTab()} />);
    await waitFor(() => expect(screen.getByTestId("browser-search-engine")).toHaveTextContent("Google"));
    const input = screen.getByTestId("browser-address");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "example.net/docs" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(actionsOf("navigate")).toHaveLength(1));
    expect(actionsOf("navigate")[0]).toMatchObject({ type: "navigate", tabId: "tab-1", url: "https://example.net/docs" });

    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "中文 搜索 & 100%" } });
    await waitFor(() => expect(screen.getByTestId("browser-address-search-hint")).toHaveTextContent("Search with Google"));
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(actionsOf("navigate")).toHaveLength(2));
    expect(actionsOf("navigate")[1]).toMatchObject({
      url: "https://www.google.com/search?q=%E4%B8%AD%E6%96%87%20%E6%90%9C%E7%B4%A2%20%26%20100%25",
    });

    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "/etc/passwd" } });
    await waitFor(() => expect(screen.getByTestId("browser-address-error")).toHaveTextContent("File paths cannot be opened here"));
    fireEvent.keyDown(input, { key: "Enter" });
    expect(actionsOf("navigate")).toHaveLength(2);
    expect(input).toHaveValue("/etc/passwd");

    // Unknown/dangerous explicit schemes are rejected too (no search fallback).
    fireEvent.change(input, { target: { value: "javascript:alert(1)" } });
    await waitFor(() => expect(screen.getByTestId("browser-address-error")).toHaveTextContent("not supported"));
    fireEvent.keyDown(input, { key: "Enter" });
    expect(actionsOf("navigate")).toHaveLength(2);

    // IME composition Enter is not a submission.
    fireEvent.change(input, { target: { value: "中文" } });
    fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(actionsOf("navigate")).toHaveLength(2);
  });

  it("navigates suggestions from local bookmarks/history with the keyboard instead of searching", async () => {
    render(<BrowserAddressBar tab={makeTab()} />);
    await waitFor(() => expect(screen.getByTestId("browser-search-engine")).toHaveTextContent("Google"));
    const input = screen.getByTestId("browser-address");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "docs" } });
    await waitFor(() => expect(screen.getAllByTestId("browser-address-suggestion").length).toBeGreaterThanOrEqual(2));
    const options = screen.getAllByTestId("browser-address-suggestion");
    expect(options[0]).toHaveTextContent("Docs guide");
    expect(options.some((option) => option.textContent?.includes("History docs"))).toBe(true);
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(screen.getAllByTestId("browser-address-suggestion")[0]).toHaveAttribute("data-active", "true");
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(screen.getAllByTestId("browser-address-suggestion")[1]).toHaveAttribute("data-active", "true");
    fireEvent.keyDown(input, { key: "ArrowUp" });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(actionsOf("navigate")).toHaveLength(1));
    expect(actionsOf("navigate")[0]).toMatchObject({ url: "https://docs.example.org/guide" });
    expect(actionsOf("navigate")[0]).not.toMatchObject({ url: expect.stringContaining("bing.com") });
  });
});
