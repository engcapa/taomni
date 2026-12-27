import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { BrowserDetachedWindow } from "./BrowserDetachedWindow";
import { resetBrowserStoreForTests } from "../../stores/browserStore";
import {
  browserQa,
  resetBrowserStubForTests,
  STUB_STATE_KEY,
} from "../../stubs/commands/browserStubState";
import { resetBrowserStubTimersForTests } from "../../stubs/commands/browser";
import { BROWSER_QA_SCENARIO_KEY } from "../../lib/browser/stubPage";
import { resetBrowserOfferPromptsForTests } from "./BrowserDialogs";


vi.mock("../../lib/ipc/browserIdentity", async (original) => {
  const actual = await original<typeof import("../../lib/ipc/browserIdentity")>();
  return {...actual,
    browserIdentityList: async () => (await import("../../stubs/commands/browser")).invokeBrowser("browser_identity_list", {}),
    listenBrowserIdentityChanges: async (fn:(e:{revision:number})=>void) =>
      (await import("../../stubs/tauri-event")).listen<{revision:number}>(actual.BROWSER_IDENTITY_CHANGE_EVENT,e=>fn(e.payload)),
  };
});

vi.mock("../../lib/ipc/files", () => ({ selectSaveFilePath: vi.fn(async () => null) }));

vi.mock("./local/LocalHtmlPane", () => ({
  LocalHtmlPane: () => <div data-testid="local-html-pane-stub" />,
}));
vi.mock("./local/LocalHtmlPendingPanel", () => ({ LocalHtmlPendingPanel: () => null }));

vi.mock("../../lib/ipc/browser", async () => {
  const helper = await import("../../test/browserStubIpc");
  return helper.createBrowserStubIpcModule();
});

const ORIGIN = "http://127.0.0.1:41234";

function seedScenario(extra: Record<string, unknown> = {}): void {
  localStorage.setItem(BROWSER_QA_SCENARIO_KEY, JSON.stringify({
    version: 1,
    origin: ORIGIN,
    nonce: "n",
    pages: {
      "/a": { title: "Page A", heading: "Page A", testid: "browser-site-page-a" },
      "/b": { title: "Page B", heading: "Page B", testid: "browser-site-page-b" },
    },
    ...extra,
  }));
}

function storedGroups(): Record<string, { tabs: { id: string; kind: string; phase: string; title: string; committedUrl: string | null }[]; activeTabId: string | null }> {
  return (JSON.parse(localStorage.getItem(STUB_STATE_KEY) ?? "{}") as { groups?: Record<string, never> }).groups ?? {};
}

describe("BrowserDetachedWindow", () => {
  beforeEach(() => {
    resetBrowserStoreForTests();
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    resetBrowserOfferPromptsForTests();
    localStorage.removeItem(STUB_STATE_KEY);
    seedScenario();
    window.location.hash = "#browser=win-1";
  });

  afterEach(() => {
    cleanup();
    resetBrowserStoreForTests();
    resetBrowserStubTimersForTests();
    resetBrowserStubForTests();
    resetBrowserOfferPromptsForTests();
    window.location.hash = "";
    document.body.innerHTML = "";
  });

  it("renders its own title bar, inline tab strip and shared chrome without a main navigation rail", async () => {
    render(<BrowserDetachedWindow id="win-1" />);
    await waitFor(() => expect(screen.getByTestId("browser-window")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId("browser-tab-strip")).toBeInTheDocument());
    expect(screen.getByTestId("browser-detached-title")).toHaveTextContent("Taomni / Browser");
    expect(screen.getByTestId("window-controls")).toBeInTheDocument();
    expect(screen.getByTestId("browser-reattach")).toBeInTheDocument();
    expect(screen.queryByTestId("browser-move-group")).toBeNull();
    await waitFor(()=>expect(document.title).toBe("Taomni / Browser · Default"));
    expect(screen.getByTestId("browser-detached-title")).toHaveTextContent("Taomni / Browser · Default");
    fireEvent.click(screen.getByTestId("browser-identity"));await screen.findByTestId("browser-identity-dialog");
    expect(screen.getByTestId("browser-identity-current")).toHaveTextContent("Default");
    expect(screen.queryByTestId("browser-identity-create")).toBeNull();
    expect(screen.queryByTestId("browser-identity-option")).toBeNull();
    fireEvent.click(screen.getByTestId("browser-identity-close"));

    // The strip lives inside the detached window itself (not portaled out).
    expect(within(screen.getByTestId("browser-window")).getByTestId("browser-tab-strip")).toBeInTheDocument();
    expect(storedGroups()["browser-win-1"]?.tabs).toHaveLength(1);
    expect(screen.queryByTestId("sidebar-rail")).toBeNull();
  });

  it("handles native page-focused commands only after the lease is ready", async () => {
    render(<BrowserDetachedWindow id="win-1" />);
    const s = await (await import("../../stubs/commands/browserStubState")).browserQa;
    void s;
    await waitFor(() => expect(screen.getByTestId("browser-workspace")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId("browser-tab")).toBeInTheDocument());
    await waitFor(() => expect(document.querySelector('[data-testid="browser-tab"]')).toBeTruthy());
    const control = (window as unknown as { __taomniBrowserStubControl?: { emitCommand: (command: string) => void } }).__taomniBrowserStubControl;
    await waitFor(() => expect(control).toBeTruthy());
    control!.emitCommand("newTab");
    await waitFor(() => expect(screen.getAllByTestId("browser-tab")).toHaveLength(2));
    expect(browserQa.commands.some((entry) => entry.command === "newTab")).toBe(true);
  });

  it("reattaches all tabs to the main group and clears the detached window", async () => {
    const view = render(<BrowserDetachedWindow id="win-1" />);
    await waitFor(() => expect(screen.getByTestId("browser-reattach")).not.toBeDisabled());
    // Navigate the initial tab so the merged tab carries a real committed URL.
    const address = screen.getByTestId("browser-address");
    fireEvent.focus(address);
    fireEvent.change(address, { target: { value: `${ORIGIN}/a` } });
    fireEvent.keyDown(address, { key: "Enter" });
    await waitFor(() => expect(browserQa.navigations).toHaveLength(1));
    fireEvent.click(screen.getByTestId("browser-reattach"));
    await waitFor(() => {
      const groups = storedGroups();
      expect(groups["main"]?.tabs?.length ?? 0).toBe(1);
      expect(groups["main"]?.tabs?.[0]?.committedUrl).toBe(`${ORIGIN}/a`);
    });
    await waitFor(() => expect(screen.queryAllByTestId("browser-tab")).toHaveLength(0));
    view.unmount();
  });

  it("warns about reload impact before a non-live reattach and keeps tabs on cancel", async () => {
    seedScenario({ transferRequiresReload: true });
    render(<BrowserDetachedWindow id="win-1" />);
    await waitFor(() => expect(screen.getByTestId("browser-reattach")).not.toBeDisabled());
    await waitFor(() => expect(storedGroups()["browser-win-1"]?.tabs).toHaveLength(1));
    // Let the new-tab address autofocus settle before opening the dialog.
    await waitFor(() => expect(screen.getByTestId("browser-address")).toHaveFocus());
    fireEvent.click(screen.getByTestId("browser-reattach"));
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-leave-dialog")).toHaveTextContent("Some pages have to reload");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveTextContent("Keep here");
    expect(screen.getByTestId("browser-leave-confirm")).toHaveTextContent("Move and reload");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-leave-cancel"));
    await waitFor(() => expect(screen.queryByTestId("browser-leave-dialog")).toBeNull());
    expect(storedGroups()["browser-win-1"]?.tabs).toHaveLength(1);
    await waitFor(() => expect(screen.getByTestId("browser-reattach")).not.toBeDisabled());

    fireEvent.click(screen.getByTestId("browser-reattach"));
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-leave-confirm"));
    await waitFor(() => expect(storedGroups()["main"]?.tabs?.length ?? 0).toBe(1));
    expect(storedGroups()["browser-win-1"]?.tabs?.length ?? 0).toBe(0);
  });

  it("shows a safe message for a mismatched window id", async () => {
    render(<BrowserDetachedWindow id="other-id" />);
    await waitFor(() => expect(screen.getByTestId("browser-window-invalid")).toBeInTheDocument());
    expect(screen.getByTestId("browser-window-invalid")).toHaveTextContent("missing a valid window ID");
    expect(screen.queryByTestId("browser-workspace")).toBeNull();
  });
});
