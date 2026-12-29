import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BrowserLocalTab, BrowserTab } from "../../../lib/ipc/browser";
import { setLocale } from "../../../lib/i18n";
import { resetLocalHtmlTabUiState, resetLocalHtmlTransferStateForTests, retainLocalHtmlForTransfer } from "../../../lib/openFile/localHtmlTransferState";
// @ts-expect-error node builtin is test-only; production compiler uses DOM globals
import { readFileSync } from "node:fs";
const localHtmlCss = readFileSync("src/components/viewer/localHtml/localHtml.css", "utf8") as string;

const mocks = vi.hoisted(() => {
  const listeners = new Set<(event: { type: string; tabId?: string }) => void>();
  return {
    listeners,
    applyBrowserAction: vi.fn(),
    browserPreferencesRead: vi.fn(),
    confirmAppDialog: vi.fn(),
    openFile: vi.fn(),
    sftpOpenPath: vi.fn(),
    openExplorer: vi.fn(),
    openWebLink: vi.fn(),
    getDefaultLinkTarget: vi.fn<() => "internal" | "system">(() => "internal"),
    refreshDefaultLinkTarget: vi.fn(async () => ({ linkTarget: "internal" as const, revision: 1 })),
    reopenLocalHtmlTab: vi.fn(),
    selectFilePath: vi.fn(),
    save: vi.fn(),
    openDocument: vi.fn(),
    checkExternal: vi.fn(),
    releaseDocument: vi.fn(),
    reloadDocument: vi.fn(),
    keepMine: vi.fn(),
    browserState: {
      status: "ready",
      snapshot: { group: { tabs: [{ id: "tab-1" }] } } as {
        group: { tabs: { id: string; kind?: string; local?: { path?: string } }[] };
      } | null,
    },
    docs: {} as Record<string, Record<string, unknown>>,
  };
});

vi.mock("../../../stores/browserStore", () => ({
  applyBrowserAction: mocks.applyBrowserAction,
  useBrowserStore: Object.assign((selector:(s:typeof mocks.browserState)=>unknown)=>selector(mocks.browserState), {
    getState: () => mocks.browserState,
    subscribe: () => () => undefined,
  }),
}));
vi.mock("../../../stores/documentStore", () => {
  const useDocumentStore = Object.assign(
    (selector: (state: { documents: typeof mocks.docs }) => unknown) => selector({ documents: mocks.docs }),
    {
      getState: () => ({
        documents: mocks.docs,
        open: mocks.openDocument,
        save: mocks.save,
        checkExternal: mocks.checkExternal,
        release: mocks.releaseDocument,
        reload: mocks.reloadDocument,
        keepMine: mocks.keepMine,
      }),
    },
  );
  return { useDocumentStore };
});
vi.mock("../../../lib/ipc/browser", async (original) => ({
  ...await original<typeof import("../../../lib/ipc/browser")>(),
  browserPreferencesRead: mocks.browserPreferencesRead,
}));
vi.mock("../../../lib/appDialogs", async (original) => ({
  ...await original<typeof import("../../../lib/appDialogs")>(),
  confirmAppDialog: mocks.confirmAppDialog,
}));
vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: mocks.openExplorer }));
vi.mock("../../../lib/openFile", () => ({ openFile: mocks.openFile }));
vi.mock("../../../lib/sftp", () => ({
  basename: (path: string) => path.split("/").pop(),
  parentPath: (path: string) => path.split("/").slice(0, -1).join("/"),
  sftpOpenPath: mocks.sftpOpenPath,
}));
vi.mock("../../../lib/ipc/files", () => ({ selectFilePath: mocks.selectFilePath }));
vi.mock("../../../lib/webLinks/openWebLink", () => ({
  openWebLink: mocks.openWebLink,
  getDefaultLinkTarget: mocks.getDefaultLinkTarget,
  refreshDefaultLinkTarget: mocks.refreshDefaultLinkTarget,
}));
vi.mock("../../../lib/browser/openLocalHtml", () => ({
  localHtmlErrorDetail: (error: unknown) => {
    if (typeof error === "string") return { detail: "Invalid preview session" };
    const candidate = error as { code?: string; message?: string };
    return { detail: candidate?.code === "NOT_FOUND" ? "The local file could not be found." : candidate?.message ?? candidate?.code ?? "Preview failed" };
  },
  reopenLocalHtmlTab: mocks.reopenLocalHtmlTab,
}));
vi.mock("../../viewer/EditorSurface", () => ({
  EditorSurface: ({ document }: { document: { content: string } }) => <textarea data-testid="viewer-editor-content" defaultValue={document.content} />,
}));
vi.mock("../browserCommands", () => ({
  onBrowserUiEvent: (listener: (event: { type: string; tabId?: string }) => void) => {
    mocks.listeners.add(listener);
    return () => { mocks.listeners.delete(listener); };
  },
}));
import { LocalHtmlPane } from "./LocalHtmlPane";

function doc(extra: Record<string, unknown> = {}) {
  return {
    key: "/docs/report.html", path: "/docs/report.html", kind: "html", content: "<h1>Report</h1>", savedContent: "<h1>Report</h1>",
    savedHash: "saved", encoding: "UTF-8", bom: false, eol: "LF", savedEncoding: "UTF-8", savedBom: false, savedEol: "LF",
    originalLineEndings: [], dirty: false, mtime: 1, size: 15, readOnly: false, loading: false, saving: false, large: false,
    truncated: false, revision: 0, chunkOffset: 0, nextOffset: 15, eof: true, ...extra,
  };
}
function makeTab(local: Partial<BrowserLocalTab> = {}, tab: Partial<BrowserTab> = {}): BrowserTab {
  return {
    id: "tab-1", kind: "local", order: 0, pinned: false, title: "report.html", committedUrl: null, pendingUrl: null, navId: 1,
    phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
    local: {
      path: "/docs/report.html", name: "report.html", allowScripts: true, allowNetwork: false, needsOpen: false,
      documentGeneration: 1, source: "local",
      preview: { url: "taomni-preview://localhost/session-1/report.html", token: "session-1", allowNetwork: false, proxyMode: "app" },
      ...local,
    },
    ...tab,
  };
}
async function readyFrame(): Promise<HTMLIFrameElement> {
  const frame = await screen.findByTestId("html-frame") as HTMLIFrameElement;
  await act(async () => { await Promise.resolve(); });
  return frame;
}
function bridge(frame: HTMLIFrameElement, token: string, data: Record<string, unknown>, source: Window | null = frame.contentWindow) {
  act(() => window.dispatchEvent(new MessageEvent("message", { source, data: { type: "taomni-html-preview", token, ...data } })));
}

beforeEach(() => {
  vi.clearAllMocks();
  setLocale("en");
  resetLocalHtmlTabUiState();
  resetLocalHtmlTransferStateForTests();
  mocks.docs = { "/docs/report.html": doc() as Record<string, unknown> };
  mocks.browserState.status = "ready";
  mocks.browserState.snapshot = { group: { tabs: [{ id: "tab-1" }] } };
  mocks.applyBrowserAction.mockResolvedValue({ accepted: true, revision: 2 });
  mocks.browserPreferencesRead.mockResolvedValue({ localHtml: { networkPolicy: "block" } });
  mocks.confirmAppDialog.mockResolvedValue(true);
  mocks.openFile.mockResolvedValue("browser:tab-1");
  mocks.sftpOpenPath.mockResolvedValue(undefined);
  mocks.openExplorer.mockResolvedValue(undefined);
  mocks.openWebLink.mockResolvedValue({ ok: true, target: "system", requestId: "r" });
  mocks.getDefaultLinkTarget.mockReturnValue("internal");
  // A queued one-shot failure belongs only to the scenario that declared it.
  mocks.save.mockReset().mockResolvedValue(undefined);
  mocks.openDocument.mockResolvedValue(undefined);
  mocks.checkExternal.mockResolvedValue(undefined);
  mocks.reopenLocalHtmlTab.mockResolvedValue({ kind: "reused", tabId: "tab-1", reference: "browser:tab-1", disposition: "focused", path: "/docs/report.html", source: "local" });
});
afterEach(() => { cleanup(); vi.useRealTimers(); resetLocalHtmlTransferStateForTests(); });

describe("LocalHtmlPane preview and layout", () => {
  it("preserves the prototype full-bleed desktop, device insets, pill address and pane dimensions", () => {
    const rule = (selector: string) => localHtmlCss.slice(localHtmlCss.indexOf(selector + " {"), localHtmlCss.indexOf("}", localHtmlCss.indexOf(selector + " {")) + 1);
    expect(rule(".html-stage")).toContain("padding: 0;");
    expect(rule('.html-stage[data-device="mobile"]')).toContain("padding: 14px 0;");
    expect(rule(".html-address")).toContain("border-radius: 15px;");
    expect(rule(".html-source")).toContain("width: 42%;");
    expect(rule(".html-console")).toContain("height: 150px;");
    expect(rule(".html-stage")).toContain("overflow: auto;");
  });

  it("does not rebuild the iframe for an equivalent tab projection", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    rerender(<LocalHtmlPane tab={makeTab()} active />);
    expect(screen.getByTestId("html-frame")).toBe(frame);
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
  });

  it.each(["app", "none"] as const)("labels the %s proxy source only while network is allowed", async (proxyMode) => {
    render(<LocalHtmlPane tab={makeTab({ allowNetwork: true, preview: { url: "taomni-preview://localhost/session-1/report.html", token: "session-1", allowNetwork: true, proxyMode } })} active />);
    const proxy = await screen.findByTestId("html-network-proxy");
    expect(proxy).toHaveAttribute("data-proxy-mode", proxyMode);
    expect(proxy).toHaveTextContent(proxyMode === "none" ? "No proxy (bypass system proxies)" : "Application proxy");
  });

  it("renders session failures with retry, Explorer locate and system-open actions", async () => {
    render(<LocalHtmlPane tab={makeTab({
      preview: undefined,
      documentGeneration: 0,
    }, { phase: "failed", error: { code: "NOT_FOUND", retryable: false, detailId: "missing" } })} active />);
    const error = await screen.findByTestId("html-error");
    expect(error).toHaveTextContent("could not be found");
    expect(screen.queryByTestId("html-frame")).toBeNull();
    fireEvent.click(screen.getByTestId("html-error-retry"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.reload", tabId: "tab-1" }));
    fireEvent.click(screen.getByTestId("html-error-system"));
    await waitFor(() => expect(mocks.sftpOpenPath).toHaveBeenCalledWith("/docs/report.html"));
    fireEvent.click(screen.getByTestId("html-error-explorer"));
    await waitFor(() => expect(mocks.openExplorer).toHaveBeenCalledWith("/docs"));
  });

  it("renders an opaque sandboxed frame with read-only local address, local badge and default offline banner", async () => {
    const { unmount } = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    expect(frame).toHaveAttribute("sandbox", "allow-scripts");
    expect(frame.getAttribute("sandbox")).not.toContain("allow-same-origin");
    expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
    expect(frame.getAttribute("allow")).toContain("camera 'none'");
    expect(frame.getAttribute("src")).toBe("taomni-preview://localhost/session-1/report.html");
    expect(screen.getByTestId("html-address")).toHaveValue("file:///docs/report.html");
    expect(screen.getByTestId("html-address")).toHaveAttribute("readonly");
    expect(screen.getByTestId("html-local-badge")).toHaveTextContent("Local file");
    expect(screen.getByTestId("html-network-allow")).toBeEnabled();
    expect(screen.queryByTestId("html-network-proxy")).toBeNull();
    expect(screen.getByTestId("html-network-banner")).toHaveTextContent("Network requests blocked");
    expect(screen.getByTestId("html-read-access")).toHaveTextContent("its declared local assets");
    expect(screen.getByTestId("html-network-banner")).toHaveTextContent("Complete WebView network isolation is not verified");
    expect(screen.getByTestId("html-network-banner")).toHaveTextContent("Scripts run in an isolated sandbox");
    fireEvent.load(frame);
    await waitFor(() => expect(screen.getByTestId("html-preview")).toHaveAttribute("data-loaded", "true"));
    unmount();
  });

  it("keeps the frame and source editor stable across split, device, zoom and console changes", async () => {
    const originalWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientWidth");
    Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get() { return this.classList?.contains("html-stage") ? 900 : 0; } });
    try {
      render(<LocalHtmlPane tab={makeTab()} active />);
      const frame = await readyFrame();
      expect(frame.style.width).toBe("900px");
      expect(screen.getByTestId("html-stage")).toHaveAttribute("data-device", "desktop");
      fireEvent.click(screen.getByTestId("html-mode-split"));
      expect(screen.getByTestId("html-source")).not.toHaveAttribute("hidden");
      expect(screen.getByTestId("viewer-editor-content")).toHaveValue("<h1>Report</h1>");
      expect(mocks.openDocument).toHaveBeenCalledWith("/docs/report.html", undefined);
      fireEvent.click(screen.getByTestId("html-device-mobile"));
      expect(frame.style.width).toBe("390px");
      expect(screen.getByTestId("html-stage")).toHaveAttribute("data-device", "mobile");
      fireEvent.click(screen.getByTestId("html-device-tablet"));
      expect(frame.style.width).toBe("768px");
      fireEvent.change(screen.getByTestId("html-zoom"), { target: { value: "125" } });
      expect(frame.style.transform).toBe("scale(1.25)");
      fireEvent.click(screen.getByTestId("html-console-toggle"));
      expect(screen.getByTestId("html-console")).toBeInTheDocument();
      fireEvent.click(screen.getByTestId("html-mode-preview"));
      expect(screen.getByTestId("html-frame")).toBe(frame);
    } finally {
      if (originalWidth) Object.defineProperty(HTMLElement.prototype, "clientWidth", originalWidth);
      else delete (HTMLElement.prototype as unknown as { clientWidth?: number }).clientWidth;
    }
  });

  it("keeps device/zoom/history/console per tab across remounts", async () => {
    const first = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    bridge(frame, "session-1", { kind: "console", level: "warn", message: "persisted line" });
    fireEvent.click(screen.getByTestId("html-device-tablet"));
    fireEvent.change(screen.getByTestId("html-zoom"), { target: { value: "150" } });
    first.unmount();
    render(<LocalHtmlPane tab={makeTab()} active />);
    const next = await screen.findByTestId("html-frame");
    expect(next.style.width).toBe("768px");
    expect(next.style.transform).toBe("scale(1.5)");
    expect(screen.getByTestId("html-console")).toHaveTextContent("persisted line");
  });

  it("rebuilds the iframe on a new preview token, clears the console and keeps valid routes", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    bridge(frame, "session-1", { kind: "console", message: "old line" });
    bridge(frame, "session-1", { kind: "navigate", href: "taomni-preview://localhost/session-1/sub/two.html" });
    expect(frame.src).toContain("/session-1/sub/two.html");
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: { url: "taomni-preview://localhost/session-2/report.html", token: "session-2", allowNetwork: true, proxyMode: "app" }, allowNetwork: true })} active />);
    const next = await screen.findByTestId("html-frame");
    expect(next).not.toBe(frame);
    expect(next.getAttribute("src")).toBe("taomni-preview://localhost/session-2/sub/two.html");
    expect(screen.queryByText("old line")).toBeNull();
    expect(screen.getByTestId("html-network-proxy")).toHaveAttribute("data-proxy-mode", "app");
  });
});

describe("LocalHtmlPane bridge messages and navigation", () => {
  it("authenticates bridge messages by frame source and token, records console/blocked entries and clears them", async () => {
    render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    bridge(frame, "session-1", { kind: "console", message: "wrong-source" }, window);
    bridge(frame, "stale", { kind: "console", message: "stale-token" });
    bridge(frame, "session-1", { kind: "console", level: "error", message: "fixture ready" });
    bridge(frame, "session-1", { kind: "blocked", message: "Blocked connect-src", href: "https://tracker.invalid/x" });
    expect(screen.queryByText("wrong-source")).toBeNull();
    expect(screen.queryByText("stale-token")).toBeNull();
    expect(screen.getByText("fixture ready")).toHaveAttribute("data-level", "error");
    expect(screen.getByTestId("html-console")).toHaveTextContent("Blocked connect-src — https://tracker.invalid/x");
    fireEvent.click(screen.getByTestId("html-console-clear"));
    expect(screen.queryByText("fixture ready")).toBeNull();
    expect(screen.getByTestId("html-console")).toHaveTextContent("No console messages");
  });

  it("navigates only inside the token root, updates the actual address, supports back/forward and returns to the entry file", async () => {
    render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    bridge(frame, "session-1", { kind: "navigate", href: "taomni-preview://localhost/other/secret.html" });
    expect(frame.src).toContain("/report.html");
    expect(screen.getByTestId("html-console")).toHaveTextContent("outside the preview root");
    bridge(frame, "session-1", { kind: "navigate", href: "taomni-preview://localhost/session-1/sub/two.html" });
    expect(frame.src).toContain("/sub/two.html");
    expect(screen.getByTestId("html-address")).toHaveValue("file:///docs/sub/two.html");
    expect(screen.getByTestId("html-return-entry")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("html-back"));
    expect(frame.src).toContain("/report.html");
    expect(screen.getByTestId("html-address")).toHaveValue("file:///docs/report.html");
    fireEvent.click(screen.getByTestId("html-forward"));
    expect(frame.src).toContain("/sub/two.html");
    fireEvent.click(screen.getByTestId("html-return-entry"));
    expect(frame.src).toContain("/report.html");
    // A new navigation truncates the forward segment.
    bridge(frame, "session-1", { kind: "navigate", href: "taomni-preview://localhost/session-1/three.html" });
    expect(screen.getByTestId("html-forward")).toBeDisabled();
  });

  it("treats same-frame author messages as untrusted and holds only one external link until parent consent", async () => {
    render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "external", href: "http://localhost/private" });
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    bridge(frame, "session-1", { kind: "external", href: "https://first.invalid/path?q=1" });
    bridge(frame, "session-1", { kind: "external", href: "https://replacement.invalid/" });
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    expect(screen.getByTestId("html-external-origin")).toHaveTextContent("https://first.invalid");
    expect(screen.getByTestId("html-external-url")).toHaveTextContent("https://first.invalid/path?q=1");
    expect(screen.queryByText("https://replacement.invalid/")).toBeNull();
    expect(screen.getByTestId("html-external-cancel")).toHaveFocus();
    expect(mocks.openWebLink).not.toHaveBeenCalled();
    await userEvent.tab();
    expect(screen.getByTestId("html-external-open")).toHaveFocus();
    fireEvent.click(screen.getByTestId("html-external-cancel"));
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    // Cooldown: a new request immediately after cancellation is ignored.
    bridge(frame, "session-1", { kind: "external", href: "https://immediate.invalid/" });
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    expect(mocks.openWebLink).not.toHaveBeenCalled();
  });

  it("uses the committed default target, allows a single-use override and dispatches through openWebLink", async () => {
    mocks.getDefaultLinkTarget.mockReturnValue("system");
    render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "external", href: "https://example.invalid/docs" });
    expect(screen.getByTestId("html-external-target-system")).toBeChecked();
    expect(screen.getByTestId("html-external-target-system").closest("label")).toHaveTextContent("default");
    fireEvent.click(screen.getByTestId("html-external-target-internal"));
    fireEvent.click(screen.getByTestId("html-external-open"));
    await waitFor(() => expect(mocks.openWebLink).toHaveBeenCalledWith(expect.objectContaining({
      href: "https://example.invalid/docs", source: "browser-local", target: "internal",
      requestId: expect.stringContaining("local-html-tab-1"),
    })));
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    expect(mocks.getDefaultLinkTarget).toHaveReturnedWith("system");
  });

  it("reports an external-link failure in the dialog with explicit retry and never dispatches twice", async () => {
    mocks.openWebLink
      .mockResolvedValueOnce({ ok: false, error: "Could not open the link.", code: "internal-failed", retryable: true, target: "internal", requestId: "r1" })
      .mockResolvedValueOnce({ ok: true, target: "internal", requestId: "r2" });
    render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "external", href: "https://example.invalid/" });
    const open = screen.getByTestId("html-external-open");
    fireEvent.click(open);
    fireEvent.click(open);
    expect(await screen.findByTestId("html-external-error")).toHaveTextContent("Could not open the link.");
    expect(mocks.openWebLink).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("html-external-retry"));
    await waitFor(() => expect(screen.queryByTestId("html-external-dialog")).toBeNull());
    expect(mocks.openWebLink).toHaveBeenCalledTimes(2);
  });

  it("cancels external confirmation on Escape, tab hide or token replacement without opening", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "external", href: "https://example.invalid/" });
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    expect(mocks.openWebLink).not.toHaveBeenCalled();
    rerender(<LocalHtmlPane tab={makeTab()} active={false} />);
    bridge(frame, "session-1", { kind: "external", href: "https://hidden.invalid/" });
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    rerender(<LocalHtmlPane tab={makeTab()} active />);
    // The earlier cancellation holds a short cooldown; wait it out before the
    // next genuine request is eligible to prompt.
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 1050)); });
    bridge(frame, "session-1", { kind: "external", href: "https://replaced.invalid/" });
    expect(screen.getByTestId("html-external-dialog")).toBeInTheDocument();
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: { url: "taomni-preview://localhost/session-2/report.html", token: "session-2", allowNetwork: false, proxyMode: "app" } })} active />);
    await waitFor(() => expect(screen.queryByTestId("html-external-dialog")).toBeNull());
    expect(mocks.openWebLink).not.toHaveBeenCalled();
  });
});

describe("LocalHtmlPane network, saving and errors", () => {
  it("allows network only for this tab through local.network and shows the proxy source", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    fireEvent.click(screen.getByTestId("html-network-allow"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.network", tabId: "tab-1", allow: true }));
    expect(mocks.browserPreferencesRead).toHaveBeenCalledTimes(1);
    expect(mocks.confirmAppDialog).not.toHaveBeenCalled();
    expect(screen.queryByTestId("html-network-proxy")).toBeNull();
    rerender(<LocalHtmlPane tab={makeTab({ allowNetwork: true, preview: { url: "taomni-preview://localhost/session-2/report.html", token: "session-2", allowNetwork: true, proxyMode: "custom" } })} active />);
    expect(await screen.findByTestId("html-network-proxy")).toHaveAttribute("data-proxy-mode", "custom");
    expect(screen.queryByTestId("html-network-allow")).toBeNull();
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    bridge(screen.getByTestId("html-frame") as HTMLIFrameElement, "session-2", { kind: "console", message: "before revoke" });
    expect(screen.getByTestId("html-console")).toHaveTextContent("before revoke");
    fireEvent.click(screen.getByTestId("html-network-block"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenLastCalledWith({ type: "local.network", tabId: "tab-1", allow: false }));
    expect(screen.queryByText("before revoke")).toBeNull();
  });

  it("requires danger confirmation for ask policy and leaves network blocked when cancelled", async () => {
    mocks.browserPreferencesRead.mockResolvedValue({ localHtml: { networkPolicy: "ask" } });
    mocks.confirmAppDialog.mockResolvedValue(false);
    render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    fireEvent.click(screen.getByTestId("html-network-allow"));
    await waitFor(() => expect(mocks.confirmAppDialog).toHaveBeenCalledWith(expect.objectContaining({ danger: true })));
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    mocks.confirmAppDialog.mockResolvedValue(true);
    fireEvent.click(screen.getByTestId("html-network-allow"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.network", tabId: "tab-1", allow: true }));
  });

  it("reports proxy failure without claiming an active proxy or falling back, and retries explicitly", async () => {
    mocks.applyBrowserAction.mockRejectedValueOnce({ code: "PROXY_FAILED", retryable: true, message: "proxy: connection refused" });
    render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    fireEvent.click(screen.getByTestId("html-network-allow"));
    expect(await screen.findByTestId("html-action-error")).toHaveTextContent("proxy: connection refused");
    expect(screen.queryByTestId("html-network-proxy")).toBeNull();
    expect(screen.getByTestId("html-network-allow")).toBeEnabled();
    fireEvent.click(screen.getByTestId("html-action-retry"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByTestId("html-action-error")).toBeNull());
  });

  it("saves the current source document before reloading the preview and keeps drafts on failure", async () => {
    mocks.docs["/docs/report.html"] = doc({ dirty: true }) as Record<string, unknown>;
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    expect(screen.getByTestId("html-dirty-banner")).toHaveTextContent("saved version on disk");
    const saveButton = screen.getByTestId("html-save-refresh");
    let finishReload!: () => void;
    const reloading = new Promise<void>(resolve => { finishReload = resolve; });
    mocks.applyBrowserAction.mockImplementationOnce(async () => {
      await reloading; return { accepted: true, revision: 2 };
    });
    fireEvent.click(saveButton);
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.reload", tabId: "tab-1" }));
    expect(mocks.save).toHaveBeenCalledExactlyOnceWith("/docs/report.html");
    expect(saveButton).toBeDisabled();
    fireEvent.click(saveButton);
    expect(mocks.save).toHaveBeenCalledTimes(1);
    await act(async () => { finishReload(); await reloading; });
    await waitFor(() => expect(saveButton).toBeEnabled());
    mocks.applyBrowserAction.mockClear();
    mocks.save.mockRejectedValueOnce(new Error("conflict: File changed on disk"));
    fireEvent.click(screen.getByTestId("html-save-refresh"));
    expect(await screen.findByTestId("html-action-error")).toHaveTextContent("conflict: File changed on disk");
    expect(mocks.save).toHaveBeenCalledTimes(2);
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    rerender(<LocalHtmlPane tab={makeTab()} active />);
    expect(screen.getByTestId("html-dirty-banner")).toHaveTextContent("saved version on disk");
  });

  it("returns the preview to the entry file after a successful save from a linked subpage", async () => {
    mocks.docs["/docs/report.html"] = doc({ dirty: true }) as Record<string, unknown>;
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "navigate", href: "taomni-preview://localhost/session-1/sub/two.html" });
    expect(frame.src).toContain("/sub/two.html");
    fireEvent.click(screen.getByTestId("html-save-refresh"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.reload", tabId: "tab-1" }));
    expect(screen.getByTestId("html-frame").getAttribute("src")).toContain("/session-1/report.html");
    expect(screen.queryByTestId("html-return-entry")).toBeNull();
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: { url: "taomni-preview://localhost/session-2/report.html", token: "session-2", allowNetwork: false, proxyMode: "app" } })} active />);
    expect((await screen.findByTestId("html-frame")).getAttribute("src")).toBe("taomni-preview://localhost/session-2/report.html");
  });

  it("falls back to the entry file when the current route is no longer valid for the new token", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "navigate", href: "taomni-preview://localhost/session-1/sub/two.html" });
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: { url: "taomni-preview://localhost/session-2/report.html", token: "session-2", allowNetwork: false, proxyMode: "app" } })} active />);
    // A browser blob session only accepts the entry document (no relative routes).
    rerender(<LocalHtmlPane tab={makeTab({ path: "/docs/report.html", documentGeneration: 3, preview: { url: "blob:http://localhost/preview", token: "stub-1", allowNetwork: false, proxyMode: "app" } })} active />);
    expect((await screen.findByTestId("html-frame")).getAttribute("src")).toBe("blob:http://localhost/preview");
  });

  it("disables save and workspace edit for read-only copies and explains why", async () => {
    mocks.docs["/docs/report.html"] = doc({ readOnly: true, readOnlyReason: "Remote temporary copy" }) as Record<string, unknown>;
    render(<LocalHtmlPane tab={makeTab({ readOnlyReason: "Remote temporary copy" })} active />);
    await readyFrame();
    expect(screen.getByTestId("html-workspace-open")).toBeDisabled();
    expect(screen.getByTestId("html-source-readonly")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("html-mode-split"));
    expect(screen.getByTestId("html-save-refresh")).toBeDisabled();
    expect(screen.getByTestId("html-readonly-reason")).toHaveTextContent("Remote temporary copy");
  });

  it("opens the file in the workspace editor unless the document is read-only", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    fireEvent.click(screen.getByTestId("html-workspace-open"));
    await waitFor(() => expect(mocks.openFile).toHaveBeenCalledWith({ path: "/docs/report.html" }, { context: "viewer", mode: "workspace" }));
    rerender(<LocalHtmlPane tab={makeTab({ readOnlyReason: "Remote copy" })} active />);
    expect(screen.getByTestId("html-workspace-open")).toBeDisabled();
  });

  it("times out loading after 15 seconds with retry, Explorer locate and system open actions", async () => {
    vi.useFakeTimers();
    render(<LocalHtmlPane tab={makeTab()} active />);
    expect(screen.queryByTestId("html-error")).toBeNull();
    act(() => { vi.advanceTimersByTime(15000); });
    vi.useRealTimers();
    expect(screen.getByTestId("html-error")).toHaveTextContent("timed out");
    fireEvent.click(screen.getByTestId("html-error-system"));
    await waitFor(() => expect(mocks.sftpOpenPath).toHaveBeenCalledWith("/docs/report.html"));
    fireEvent.click(screen.getByTestId("html-error-explorer"));
    await waitFor(() => expect(mocks.openExplorer).toHaveBeenCalledWith("/docs"));
    fireEvent.click(screen.getByTestId("html-error-retry"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.reload", tabId: "tab-1" }));
  });

  it("triggers save-and-refresh from the browser localSave UI event only when the writable split is active", async () => {
    mocks.docs["/docs/report.html"] = doc({ dirty: true }) as Record<string, unknown>;
    render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    act(() => { mocks.listeners.forEach((listener) => listener({ type: "localSave", tabId: "tab-1" })); });
    expect(mocks.save).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("html-mode-split"));
    act(() => { mocks.listeners.forEach((listener) => listener({ type: "localSave", tabId: "other" })); });
    expect(mocks.save).not.toHaveBeenCalled();
    act(() => { mocks.listeners.forEach((listener) => listener({ type: "localSave", tabId: "tab-1" })); });
    await waitFor(() => expect(mocks.save).toHaveBeenCalledWith("/docs/report.html"));
  });
  it("releases a closed tab only when the live snapshot no longer references its canonical path", async () => {
    mocks.browserState.snapshot = { group: { tabs: [{ id: "tab-3", kind: "local", local: { path: "/docs/report.html" } }] } };
    const first = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    first.unmount();
    await Promise.resolve();
    expect(mocks.releaseDocument).not.toHaveBeenCalled();

    mocks.browserState.snapshot = { group: { tabs: [] } };
    const second = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    second.unmount();
    await waitFor(() => expect(mocks.releaseDocument).toHaveBeenCalledWith("/docs/report.html"));
  });

  it("keeps drafts when the surface is released without an authoritative snapshot", async () => {
    mocks.browserState.status = "idle";
    mocks.browserState.snapshot = null;
    const view = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    view.unmount();
    await Promise.resolve();
    expect(mocks.releaseDocument).not.toHaveBeenCalled();
  });

  it("does not release a path still referenced by another local tab", async () => {
    mocks.browserState.snapshot = {
      group: { tabs: [{ id: "tab-2", kind: "local", local: { path: "/docs/report.html" } }] },
    };
    const view = render(<LocalHtmlPane tab={makeTab()} active />);
    await readyFrame();
    view.unmount();
    await Promise.resolve();
    expect(mocks.releaseDocument).not.toHaveBeenCalled();
  });

  it("retains a temporary transferred local tab for the target owner", async () => {
    mocks.docs["/docs/report.html"] = doc({ readOnly: true, readOnlyReason: "Remote temporary copy" }) as Record<string, unknown>;
    mocks.browserState.snapshot = { group: { tabs: [] } };
    const releaseRetention = retainLocalHtmlForTransfer([{ id: "tab-1", path: "/docs/report.html" }]);
    const transferred = makeTab({ source: "remote-temp", readOnlyReason: "Remote temporary copy" }, { id: "tab-1" });
    const view = render(<LocalHtmlPane tab={transferred} active />);
    await readyFrame();
    view.unmount();
    await Promise.resolve();
    expect(mocks.releaseDocument).not.toHaveBeenCalled();
    releaseRetention();

    // A later unmount without transfer retention releases the last owner.
    const owner = render(<LocalHtmlPane tab={transferred} active />);
    await readyFrame();
    owner.unmount();
    await waitFor(() => expect(mocks.releaseDocument).toHaveBeenCalledWith("/docs/report.html"));
  });
});

describe("LocalHtmlPane needs-open recovery card", () => {
  it("shows the reopen card without granting or running scripts until the user opens it", async () => {
    const needsOpen = makeTab({ needsOpen: true, preview: undefined, documentGeneration: 0 });
    render(<LocalHtmlPane tab={needsOpen} active />);
    expect(screen.getByTestId("html-needs-open")).toBeInTheDocument();
    expect(screen.getByTestId("html-needs-open-path")).toHaveTextContent("/docs/report.html");
    expect(screen.queryByTestId("html-frame")).toBeNull();
    expect(mocks.reopenLocalHtmlTab).not.toHaveBeenCalled();
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    await waitFor(() => expect(mocks.reopenLocalHtmlTab).toHaveBeenCalledWith({
      tabId: "tab-1", path: "/docs/report.html", source: "local", readOnlyReason: undefined, signal: expect.any(AbortSignal),
    }));
  });

  it("ignores a file picker result delivered after the restored owner changes", async () => {
    let finish!: (path: string) => void;
    mocks.selectFilePath.mockImplementationOnce(() => new Promise<string>((resolve) => { finish = resolve; }));
    const first = makeTab({ needsOpen: true, preview: undefined });
    const next = makeTab({ needsOpen: true, preview: undefined, path: "/new.htm" }, { id: "tab-2" });
    const pane = render(<LocalHtmlPane tab={first} active />);
    const relocate = screen.getByTestId("html-needs-open-relocate");
    fireEvent.click(relocate);
    expect(relocate).toHaveAttribute("aria-busy", "true");
    expect(screen.getByTestId("html-needs-open-open")).toBeDisabled();
    fireEvent.click(relocate);
    expect(mocks.selectFilePath).toHaveBeenCalledTimes(1);
    pane.rerender(<LocalHtmlPane tab={next} active />);
    await act(async () => finish("/old.htm"));
    expect(mocks.reopenLocalHtmlTab).not.toHaveBeenCalled();
    expect(screen.getByTestId("html-needs-open-open")).toBeEnabled();
    expect(screen.getByTestId("html-needs-open-path")).toHaveTextContent("/new.htm");
  });

  it("reports a missing file with relocate, Explorer, system-open and remove actions", async () => {
    mocks.reopenLocalHtmlTab.mockResolvedValueOnce({ kind: "failed", code: "NOT_FOUND", detail: "The local file could not be found.", retryable: false });
    render(<LocalHtmlPane tab={makeTab({ needsOpen: true, preview: undefined, source: "remote-temp", readOnlyReason: "Read-only copy" })} active />);
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    expect(await screen.findByTestId("html-needs-open-error")).toHaveTextContent("could not be found");
    expect(screen.getByTestId("html-needs-open-missing")).toBeInTheDocument();
    expect(screen.queryByTestId("html-needs-open-retry")).toBeNull();
    mocks.selectFilePath.mockResolvedValueOnce("/moved/report.html");
    fireEvent.click(screen.getByTestId("html-needs-open-relocate"));
    await waitFor(() => expect(mocks.reopenLocalHtmlTab).toHaveBeenLastCalledWith(expect.objectContaining({ path: "/moved/report.html", source: "remote-temp" })));
    fireEvent.click(screen.getByTestId("html-needs-open-remove"));
    await waitFor(() => expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "close", tabId: "tab-1" }));
    expect(mocks.reopenLocalHtmlTab).toHaveBeenCalledTimes(2);
  });
});

describe("local preview consent ownership", () => {
  it("keeps the error and retry controls visible when a preview session is invalid", async () => {
    const { rerender } = render(<LocalHtmlPane tab={makeTab({ preview: {
      url: "https://example.invalid/file.html", token: "session-1", allowNetwork: false, proxyMode: "app",
    } })} active />);
    expect(screen.queryByTestId("html-frame")).toBeNull();
    expect(screen.getByTestId("html-error")).toHaveTextContent("Invalid preview session");
    expect(screen.getByTestId("html-error-retry")).toBeEnabled();
    expect(screen.getByTestId("html-stage").querySelector('[role="status"]')).toBeNull();
    rerender(<LocalHtmlPane tab={makeTab()} active />);
    expect(await readyFrame()).toHaveAttribute("sandbox", "allow-scripts");
    expect(screen.queryByTestId("html-error")).toBeNull();
  });

  it.each(["resolved", "rejected"])("ignores a %s dispatch after a different document takes over", async (result) => {
    let finish!: () => void;
    mocks.openWebLink.mockImplementationOnce(() => new Promise((resolve, reject) => {
      finish = () => result === "resolved" ? resolve({ ok: true }) : reject(new Error("old dispatch failed"));
    }));
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    bridge(await readyFrame(), "session-1", { kind: "external", href: "https://first.invalid/" });
    fireEvent.click(screen.getByTestId("html-external-open"));
    expect(mocks.openWebLink).toHaveBeenCalledTimes(1);
    vi.useFakeTimers();
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: {
      url: "taomni-preview://localhost/session-2/report.html", token: "session-2", allowNetwork: false, proxyMode: "app",
    } })} active />);
    act(() => vi.advanceTimersByTime(1100));
    bridge(screen.getByTestId("html-frame") as HTMLIFrameElement, "session-2", { kind: "external", href: "https://second.invalid/" });
    vi.useRealTimers();
    expect(screen.getByTestId("html-external-origin")).toHaveTextContent("https://second.invalid");
    await act(async () => finish());
    expect(screen.getByTestId("html-external-origin")).toHaveTextContent("https://second.invalid");
    expect(screen.queryByTestId("html-external-error")).toBeNull();
    expect(screen.getByTestId("html-external-open")).toBeEnabled();
    fireEvent.click(screen.getByTestId("html-external-cancel"));
    expect(mocks.openWebLink).toHaveBeenCalledTimes(1);
  });

  it("assigns distinct bounded request IDs to explicit gestures across remounts", async () => {
    for (const id of ["tab-1", "tab-1", "a".repeat(128)]) {
      const { unmount } = render(<LocalHtmlPane tab={makeTab({}, { id })} active />);
      bridge(await readyFrame(), "session-1", { kind: "external", href: "https://first.invalid/" });
      await act(async () => { fireEvent.click(screen.getByTestId("html-external-open")); });
      unmount();
    }
    const ids = mocks.openWebLink.mock.calls.map(([request]) => request.requestId);
    expect(new Set(ids).size).toBe(3);
    for (const id of ids) expect(new TextEncoder().encode(id).length).toBeLessThanOrEqual(128);
  });

  it("cancels pending consent on an in-frame document change even when the root token stays valid", async () => {
    render(<LocalHtmlPane tab={makeTab()} active />);
    const frame = await readyFrame();
    bridge(frame, "session-1", { kind: "external", href: "https://first.invalid/" });
    expect(screen.getByTestId("html-external-dialog")).toBeVisible();
    bridge(frame, "session-1", { kind: "navigate", href: "next.html" });
    expect(frame.getAttribute("src")).toContain("/next.html");
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    expect(mocks.openWebLink).not.toHaveBeenCalled();
  });
});

describe("local preview action lifetime", () => {
  it("reads current policy again on an explicit retry and respects a new refusal", async () => {
    mocks.applyBrowserAction.mockRejectedValueOnce({ code: "PROXY_FAILED", retryable: true });
    render(<LocalHtmlPane tab={makeTab()} active />);
    fireEvent.click(screen.getByTestId("html-network-allow"));
    await screen.findByTestId("html-action-retry");
    mocks.browserPreferencesRead.mockResolvedValue({ localHtml: { networkPolicy: "ask" } });
    mocks.confirmAppDialog.mockResolvedValueOnce(false);
    fireEvent.click(screen.getByTestId("html-action-retry"));
    await waitFor(() => expect(mocks.confirmAppDialog).toHaveBeenCalledOnce());
    expect(mocks.browserPreferencesRead).toHaveBeenCalledTimes(2);
    expect(mocks.applyBrowserAction).toHaveBeenCalledOnce();
    expect(screen.getByTestId("html-network-allow")).toBeEnabled();
  });

  it("retires a pending network confirmation when another document replaces the frame", async () => {
    let finish!: (answer: boolean) => void;
    mocks.browserPreferencesRead.mockResolvedValue({ localHtml: { networkPolicy: "ask" } });
    mocks.confirmAppDialog.mockImplementationOnce(() => new Promise<boolean>(resolve => { finish = resolve; }));
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    fireEvent.click(screen.getByTestId("html-network-allow"));
    await waitFor(() => expect(mocks.confirmAppDialog).toHaveBeenCalledOnce());
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: {
      url: "taomni-preview://localhost/next/report.html", token: "next", allowNetwork: false, proxyMode: "app",
    } })} active />);
    await act(async () => finish(true));
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    expect(screen.getByTestId("html-network-allow")).toBeEnabled();
  });

  it("coalesces repeated actions while reading policy and rejects an invalidated answer", async () => {
    let finish!: () => void;
    const policy = new Promise(resolve => { finish = () => resolve({ localHtml: { networkPolicy: "block" } }); });
    mocks.browserPreferencesRead.mockReturnValue(policy);
    render(<LocalHtmlPane tab={makeTab()} active />);
    fireEvent.click(screen.getByTestId("html-network-allow"));
    fireEvent.click(screen.getByTestId("html-network-allow"));
    act(() => { window.dispatchEvent(new Event("taomni:browser-preferences")); });
    await act(async () => finish());
    expect(mocks.browserPreferencesRead).toHaveBeenCalledOnce();
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    expect(screen.getByTestId("html-network-allow")).toBeEnabled();
  });

  it.each([true, false])("ignores stale save completion after a replacement, success=%s", async (success) => {
    mocks.docs["/docs/report.html"] = doc({ dirty: true }) as Record<string, unknown>;
    let finish!: () => void;
    mocks.save.mockImplementationOnce(() => new Promise<void>((resolve, reject) => {
      finish = () => success ? resolve() : reject(new Error("old save failed"));
    }));
    const { rerender } = render(<LocalHtmlPane tab={makeTab()} active />);
    fireEvent.click(screen.getByTestId("html-save-refresh"));
    expect(mocks.save).toHaveBeenCalledOnce();
    rerender(<LocalHtmlPane tab={makeTab({ documentGeneration: 2, preview: {
      url: "taomni-preview://localhost/next/report.html", token: "next", allowNetwork: false, proxyMode: "app",
    } })} active />);
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    bridge(await readyFrame(), "next", { kind: "console", message: "new document" });
    await act(async () => finish());
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    expect(screen.getByTestId("html-console")).toHaveTextContent("new document");
    expect(screen.queryByTestId("html-action-error")).toBeNull();
    expect(screen.getByTestId("html-save-refresh")).toBeEnabled();
  });
});
