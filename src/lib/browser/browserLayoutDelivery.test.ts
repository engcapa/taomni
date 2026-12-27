import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { browserApply, type BrowserApplyResult, type BrowserSnapshot } from "../ipc/browser";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { reportBrowserLayout, resetBrowserLayoutReport, setBrowserShellOcclusion } from "./browserLayout";

vi.mock("../ipc/browser", async (load) => ({
  ...await load<typeof import("../ipc/browser")>(), browserApply: vi.fn(),
}));
const first = { x: 42, y: 70, width: 700, height: 400 };
const measured = { x: 44, y: 78, width: 680, height: 380 };
const snapshot = (navId: number): BrowserSnapshot => ({
  revision: 3, downloads: [], offers: [], decisions: [],
  group: { id: "group-a", windowLabel: "main", activeTabId: "tab-a", tabs: [{
    id: "tab-a", kind: "web", phase: "ready", navId, committedUrl: "https://example.test/",
    pendingUrl: null, title: "Original", order: 0, pinned: false, canGoBack: false, canGoForward: false, zoom: 1,
  }] },
});
const calls = () => vi.mocked(browserApply).mock.calls.map(([args]) => args);
let frames: FrameRequestCallback[] = [];
const settle = async () => { await Promise.resolve(); await Promise.resolve(); };
const paint = () => frames.splice(0).forEach((frame) => frame(0));

describe("owned browser native-view layout delivery", () => {
  beforeEach(() => {
    frames = [];
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((frame) => { frames.push(frame); return frames.length; });
    vi.mocked(browserApply).mockReset().mockResolvedValue({ accepted: true, revision: 3, result: { applied: true } });
    resetBrowserStoreForTests();
    useBrowserStore.setState({ status:"ready", leaseId:"lease-a", epoch:1, mountId:"mount-a", groupId:"group-a", windowLabel:"main", snapshot: snapshot(4) });
  });
  afterEach(() => { resetBrowserLayoutReport(); resetBrowserStoreForTests(); vi.restoreAllMocks(); });

  for (const failure of ["transport", "refused", "not applied"] as const) {
    it(`a ${failure} reply never suppresses the next genuine same-rectangle report`, async () => {
      const ipc = vi.mocked(browserApply);
      if (failure === "transport") ipc.mockRejectedValueOnce(new Error("Unavailable"));
      else ipc.mockResolvedValueOnce({ accepted: failure === "not applied", revision:3, result:{ applied:false } });
      reportBrowserLayout(first,true);
      await settle();
      reportBrowserLayout(first,true);
      await settle();
      reportBrowserLayout(first,true);
      expect(calls()).toHaveLength(2);
      expect(calls()[0].action).toMatchObject({ type:"layout", visible:true, rect:first });
      expect(calls()[1].action).toMatchObject({ type:"layout", visible:true, rect:first });
      expect(calls()[1].requestId).not.toBe(calls()[0].requestId);
    });
  }

  it("recovers at most once from a fresh DOM measurement, never reuses stale geometry or busy-loops", async () => {
    vi.mocked(browserApply).mockRejectedValue(new Error("Unavailable"));
    let current = first;
    const measure = vi.fn(() => ({ rect:current, surfaceVisible:true }));
    reportBrowserLayout(first,true,measure);
    await settle(); current = measured; paint(); await settle(); paint(); await settle();
    expect(measure).toHaveBeenCalledTimes(1);
    expect(calls()).toHaveLength(2);
    expect(calls()[1].action).toMatchObject({ type:"layout", rect:measured, visible:true });
  });

  it("never resends a failed show once an owned overlay has delivered a newer hide", async () => {
    let reject!: (reason: Error) => void;
    vi.mocked(browserApply).mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
    const measure = vi.fn(() => ({ rect:measured, surfaceVisible:true }));
    reportBrowserLayout(first,true,measure);
    setBrowserShellOcclusion(1);
    reject(new Error("late failure")); await settle(); paint();
    expect(measure).not.toHaveBeenCalled();
    expect(calls().map((c) => c.action.type === "layout" && c.action.visible)).toEqual([true,false]);
  });

  for (const change of ["surface unmounted","lease replaced","new document","identity switching","hidden","changed measurement owner"] as const) {
    it(`will not resurrect a visible surface when ${change}`, async () => {
      vi.mocked(browserApply).mockRejectedValueOnce(new Error("Unavailable"));
      const measure = vi.fn(() => ({ rect:measured, surfaceVisible:true }));
      reportBrowserLayout(first,true,measure); await settle();
      if (change === "surface unmounted") resetBrowserLayoutReport();
      if (change === "lease replaced") useBrowserStore.setState({leaseId:"lease-b",epoch:2});
      if (change === "new document") useBrowserStore.setState({snapshot: snapshot(5)});
      if (change === "identity switching") useBrowserStore.setState({identitySwitch:{ requestId:"new",targetIdentityId:"other" }});
      if (change === "hidden") useBrowserStore.setState({windowHidden:true});
      if (change === "changed measurement owner") reportBrowserLayout(first,false,() => null);
      paint(); await settle();
      expect(calls().filter((c) => c.action.type === "layout" && c.action.visible)).toHaveLength(1);
      expect(measure).not.toHaveBeenCalled();
    });
  }

  it("an old refusal cannot remeasure a replacement surface reporting identical geometry", async () => {
    let reject!: (reason: Error) => void;
    vi.mocked(browserApply).mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
    const original = vi.fn(() => ({ rect: measured, surfaceVisible: true }));
    const replacement = vi.fn(() => ({ rect: first, surfaceVisible: true }));
    reportBrowserLayout(first, true, original);
    reportBrowserLayout(first, true, replacement);
    reject(new Error("retired view")); await settle(); paint(); await settle();
    expect(original).not.toHaveBeenCalled();
    expect(replacement).not.toHaveBeenCalled();
    expect(calls()).toHaveLength(1);
    reportBrowserLayout(first, true, replacement);
    expect(calls()).toHaveLength(2);
  });

  it("a superseded refusal cannot erase the current accepted delivery", async () => {
    let finish!: (reply:BrowserApplyResult) => void;
    vi.mocked(browserApply).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    reportBrowserLayout(first,true); reportBrowserLayout(measured,true);
    await settle(); finish({accepted:false,revision:3}); await settle();
    reportBrowserLayout(measured,true);
    expect(calls()).toHaveLength(2);
  });
});
