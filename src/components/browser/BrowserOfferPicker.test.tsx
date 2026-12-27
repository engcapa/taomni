import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BrowserSnapshot } from "../../lib/ipc/browser";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { BrowserOfferPicker, resetBrowserOfferPromptsForTests } from "./BrowserOfferPicker";

const api = vi.hoisted(() => ({ picker: vi.fn(), apply: vi.fn(), snapshot: vi.fn() }));
vi.mock("@tauri-apps/api/core", async (original) => ({ ...(await original<typeof import("@tauri-apps/api/core")>()), invoke: api.picker }));
vi.mock("../../lib/runtime", async (original) => ({ ...(await original<typeof import("../../lib/runtime")>()), isTauriRuntime: () => true }));
vi.mock("../../lib/ipc/browser", async (original) => ({ ...(await original<typeof import("../../lib/ipc/browser")>()), browserApply: api.apply, browserSnapshot: api.snapshot }));

const snap = (offer = true): BrowserSnapshot => ({
  revision: 1, group: { id: "grp", windowLabel: "main", activeTabId: null, tabs: [] },
  pendingRestore: null, downloads: [], decisions: [],
  offers: offer ? [{ offerId: "one", suggestedName: "ordinary.txt", size: 4, kind: "native-response",
    sourceOrigin: "https://files.example", createdAt: 1, expiresAt: 60000 }] : [],
} as BrowserSnapshot);
const seed = (lease: string, offer = true) => useBrowserStore.setState({
  status: "ready", windowLabel: "main", groupId: "grp", mountId: lease, leaseId: lease,
  epoch: 1, revision: 1, snapshot: snap(offer),
});
const chooser = () => api.picker.mock.calls.filter(c => c[0] === "browser_download_pick_path");
const decisions = () => api.apply.mock.calls.map(c => c[0].action);

describe("an unfinished native save choice is not a user's cancellation", () => {
  beforeEach(() => { resetBrowserStoreForTests(); resetBrowserOfferPromptsForTests(); vi.clearAllMocks();
    api.apply.mockReset().mockResolvedValue({accepted: true, revision: 1});
    api.picker.mockReset(); api.snapshot.mockReset().mockResolvedValue(snap()); seed("old");
  });
  afterEach(() => { cleanup(); resetBrowserOfferPromptsForTests(); resetBrowserStoreForTests(); });

  it("presents a bounded failure, then rechecks the original offer before an explicitly requested new chooser", async () => {
    api.picker.mockRejectedValueOnce(new Error("must-not-show-private-machine-details")).mockResolvedValueOnce("chosen-on-retry");
    render(<BrowserOfferPicker />);
    const panel = await screen.findByTestId("browser-save-pick-error");
    expect(panel).not.toHaveTextContent("must-not-show"); expect(decisions()).toEqual([]);
    expect(chooser()).toHaveLength(1); expect(screen.getByTestId("browser-save-pick-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-save-pick-retry"));
    await waitFor(() => expect(decisions()).toEqual([{type:"download.choose",offerId:"one",path:"chosen-on-retry"}]));
    expect(api.snapshot).toHaveBeenCalledWith("old",1); expect(chooser()).toHaveLength(2);
  });

  it("shows a single recovery review while two mounted hosts share the same shell", async () => {
    api.picker.mockRejectedValueOnce(new Error("unavailable"));
    render(<><BrowserOfferPicker /><BrowserOfferPicker /></>);
    await waitFor(() => expect(screen.getAllByTestId("browser-save-pick-error")).toHaveLength(1));
    expect(chooser()).toHaveLength(1);expect(decisions()).toEqual([]);
  });

  it("does not interpret a missing platform reply as an explicit no-selection", async () => {
    api.picker.mockResolvedValueOnce(undefined); render(<BrowserOfferPicker />);
    expect(await screen.findByTestId("browser-save-pick-error")).toBeVisible();
    expect(decisions()).toEqual([]); expect(chooser()).toHaveLength(1);
  });

  it("does not reopen or cancel when the authoritative recheck fails", async () => {
    api.picker.mockRejectedValueOnce(new Error("unavailable")); render(<BrowserOfferPicker />);
    api.snapshot.mockRejectedValueOnce(new Error("temporary"));
    fireEvent.click(await screen.findByTestId("browser-save-pick-retry"));
    await waitFor(() => expect(screen.getByTestId("browser-save-pick-error")).toHaveTextContent("could not be verified"));
    expect(decisions()).toEqual([]); expect(chooser()).toHaveLength(1);
  });

  it.each(["rejected", "unknown"])("does not send a cancellation or replay the path after a %s Core choice", async (kind) => {
    api.picker.mockResolvedValueOnce("first-user-choice");
    if (kind === "unknown") api.apply.mockRejectedValueOnce(new Error("lost reply"));
    else api.apply.mockResolvedValueOnce({accepted:false,revision:1});
    render(<BrowserOfferPicker />); const panel=await screen.findByTestId("browser-save-pick-error");
    expect(panel).not.toHaveTextContent("first-user-choice"); expect(decisions()).toHaveLength(1);
    api.snapshot.mockResolvedValueOnce(snap(false));
    fireEvent.click(screen.getByTestId("browser-save-pick-retry"));
    await waitFor(() => expect(screen.queryByTestId("browser-save-pick-error")).not.toBeInTheDocument());
    expect(chooser()).toHaveLength(1); expect(decisions()).toEqual([{type:"download.choose",offerId:"one",path:"first-user-choice"}]);
  });

  it("sends a cancellation only when the user explicitly cancels a still-owned live offer", async () => {
    api.picker.mockRejectedValueOnce(new Error("unavailable")); render(<BrowserOfferPicker />);
    fireEvent.click(await screen.findByTestId("browser-save-pick-cancel"));
    await waitFor(() => expect(decisions()).toEqual([{type:"download.choose",offerId:"one",path:null}]));
    expect(api.snapshot).toHaveBeenCalledWith("old",1);expect(chooser()).toHaveLength(1);
  });

  it("does not answer for a replacement owner while the recheck is in flight", async () => {
    api.picker.mockRejectedValueOnce(new Error("unavailable")); render(<BrowserOfferPicker />);
    let complete!: (value:BrowserSnapshot) => void; api.snapshot.mockReturnValueOnce(new Promise<BrowserSnapshot>(r => { complete=r; }));
    fireEvent.click(await screen.findByTestId("browser-save-pick-cancel"));
    await waitFor(() => expect(api.snapshot).toHaveBeenCalledWith("old",1));
    act(() => seed("replacement",false)); await act(async () => {complete(snap());});
    expect(chooser()).toHaveLength(1); expect(decisions()).toEqual([]);expect(screen.queryByTestId("browser-save-pick-error")).not.toBeInTheDocument();
  });
});
