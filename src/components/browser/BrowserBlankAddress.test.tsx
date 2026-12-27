import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { browserApply, browserSnapshot, type BrowserAction, type BrowserApplyResult, type BrowserSnapshot, type BrowserTab } from "../../lib/ipc/browser";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { BrowserAddressBar } from "./BrowserAddressBar";

vi.mock("../../lib/ipc/browser", async (load) => ({
  ...await load<typeof import("../../lib/ipc/browser")>(),
  browserApply: vi.fn(),
  browserSnapshot: vi.fn(),
}));

const tab: BrowserTab = {
  id: "blank-1", kind: "web", order: 0, pinned: false, title: "New tab",
  committedUrl: null, pendingUrl: null, navId: 0, phase: "blank",
  canGoBack: false, canGoForward: false, zoom: 1,
};
const snapshot = (revision: number, current = tab): BrowserSnapshot => ({
  revision, group: { id: "group-a", windowLabel: "main", activeTabId: current.id, tabs: [current] },
  pendingRestore: null, downloads: [], offers: [], decisions: [],
});
const actions = (type: BrowserAction["type"]) => vi.mocked(browserApply).mock.calls.map(([a]) => a).filter((a) => a.action.type === type);
const expected = "http://localhost:8123/a";
let finishClaim: (result: BrowserApplyResult) => void;

function editAndSubmit() {
  render(<><BrowserAddressBar tab={tab} /><button type="button">Tools</button></>);
  const input = screen.getByTestId("browser-address");
  act(() => input.focus());
  fireEvent.change(input, { target: { value: expected } });
  fireEvent.keyDown(input, { key: "Enter" });
  return input;
}

describe("first address in an owned desktop blank tab", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    resetBrowserStoreForTests();
    useBrowserStore.setState({ status: "ready", leaseId: "lease-a", epoch: 3,
      mountId: "mount-a", groupId: "group-a", windowLabel: "main", revision: 6, snapshot: snapshot(6) });
    vi.mocked(browserApply).mockImplementation(async (args) => {
      if (args.action.type === "tab.claim") return new Promise((resolve) => { finishClaim = resolve; });
      return { accepted: true, revision: 6 };
    });
    vi.mocked(browserSnapshot).mockResolvedValue(snapshot(7));
  });
  afterEach(() => { cleanup(); resetBrowserStoreForTests(); });

  it("waits for the user's own pending first edit, reads its acknowledged revision, then dispatches exactly once", async () => {
    const input = editAndSubmit();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(actions("tab.claim")).toHaveLength(1);
    expect(actions("navigate")).toHaveLength(0);
    expect(input).toHaveAttribute("aria-busy", "true");
    await act(async () => finishClaim({ accepted: true, revision: 7, result: { claimed: true } }));
    expect(browserSnapshot).toHaveBeenCalledWith("lease-a", 3);
    await waitFor(() => expect(actions("focus")).toHaveLength(1));
    expect(actions("navigate")).toHaveLength(1);
    expect(actions("navigate")[0]).toMatchObject({ leaseId: "lease-a", epoch: 3, baseRevision: 7,
      action: { type: "navigate", tabId: tab.id, url: expected } });
    expect(useBrowserStore.getState().addressDrafts[tab.id]).toBeUndefined();
  });

  for (const change of ["lease", "document", "new edit", "focus", "Escape"] as const) {
    it(`does not dispatch the old Enter after a different ${change} arrives before the claim`, async () => {
      const input = editAndSubmit();
      if (change === "lease") act(() => useBrowserStore.setState({ leaseId: "lease-b", epoch: 4,
        addressDrafts: { [tab.id]: "new-owner.example" } }));
      if (change === "document") act(() => useBrowserStore.setState({ revision: 7,
        snapshot: snapshot(7, { ...tab, navId: 1, phase: "loading", pendingUrl: "https://other.example/" }) }));
      if (change === "new edit") fireEvent.change(input, { target: { value: "later.example" } });
      if (change === "focus") act(() => screen.getByRole("button", { name: "Tools" }).focus());
      if (change === "Escape") fireEvent.keyDown(input, { key: "Escape" });
      await act(async () => finishClaim({ accepted: true, revision: 7, result: { claimed: true } }));
      expect(actions("navigate")).toHaveLength(0);
      expect(actions("focus")).toHaveLength(0);
      if (change === "lease") expect(useBrowserStore.getState().addressDrafts[tab.id]).toBe("new-owner.example");
      if (change === "new edit") expect(input).toHaveValue("later.example");
      if (change === "focus") expect(screen.getByRole("button", { name: "Tools" })).toHaveFocus();
    });
  }

  it("never repeats a structured claim refusal and retains the owned draft for a deliberate new Enter", async () => {
    const input = editAndSubmit();
    await act(async () => finishClaim({ accepted: false, revision: 7, result: { needsConfirmation: true } }));
    expect(actions("tab.claim")).toHaveLength(1);
    expect(actions("navigate")).toHaveLength(0);
    expect(input).toHaveFocus();
    expect(input).toHaveValue(expected);
    expect(input).toHaveAccessibleDescription(/Navigation wasn't confirmed/);
    fireEvent.keyDown(input, { key: "Enter" });
    expect(actions("tab.claim")).toHaveLength(2);
    expect(actions("navigate")).toHaveLength(0);
    await act(async () => finishClaim({ accepted: true, revision: 7, result: { claimed: true } }));
    await waitFor(() => expect(actions("navigate")).toHaveLength(1));
  });

  it("reconciles one pre-mutation claim conflict with the same request ID and exact same blank source", async () => {
    const input = editAndSubmit();
    await act(async () => finishClaim({ accepted: false, revision: 7 }));
    const claims = actions("tab.claim");
    expect(claims.map((call) => call.baseRevision)).toEqual([6, 7]);
    expect(claims[1].requestId).toBe(claims[0].requestId);
    expect(actions("navigate")).toHaveLength(0);
    await act(async () => finishClaim({ accepted: true, revision: 7, result: { claimed: false } }));
    expect(actions("navigate")).toHaveLength(1);
    expect(input).not.toHaveAttribute("aria-busy");
  });

  it("a conflict arriving after the lease is replaced cannot issue a claim against a same-named tab", async () => {
    editAndSubmit();
    act(() => useBrowserStore.setState({ leaseId: "lease-b", epoch: 4, revision: 7, snapshot: snapshot(7) }));
    await act(async () => finishClaim({ accepted: false, revision: 7 }));
    expect(actions("tab.claim")).toHaveLength(1);
    expect(actions("navigate")).toHaveLength(0);
  });

  it("will not send a first blank navigation with a promise revision the authoritative readback did not reach", async () => {
    vi.mocked(browserSnapshot).mockResolvedValue(snapshot(6));
    const input = editAndSubmit();
    await act(async () => finishClaim({ accepted: true, revision: 7 }));
    expect(actions("navigate")).toHaveLength(0);
    expect(input).toHaveAccessibleDescription(/Navigation wasn't confirmed/);
  });
});
