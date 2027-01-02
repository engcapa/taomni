import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import BrowserView from "./BrowserView";
import type { Api, NetworkStatus, State } from "./control";

afterEach(cleanup);

function initial(): State {
  return {
    revision: 7, hostInstance: "original", version: "0.2.0", engine: "ready",
    settings: { custom: {}, profile: {
      defaultId: "one", startup: "ask", rules: [], identities: [
        { id: "one", name: "Work", enabled: true, bookmarks: [], preferences: {
          search: "https://example.org/?q={query}", showCompleted: true, network: { mode: "direct" },
        } },
      ],
    } },
    networkStatus: {
      policyRevision: 2, applicationRevision: "42", applicationRoute: "direct",
      transportPolicy: "chromeDefault", repairRequired: false, diagnosticAvailable: false,
      sandboxPreference: "always", capabilities: { sandboxDiagnostic: { state: "unknown" } } as NetworkStatus["capabilities"],
      identities: { one: {
        effectiveRoute: "direct", actualSandbox: "notRunning", tabs: 2, downloads: 1,
        reviewRequired: true, routeRevision: 3,
      } },
    },
  };
}
const preview = {
  identityId: "one", address: "https://example.org/", origin: "https://example.org", effective: "direct",
  routeRevision: 3, review: { id: "first-window", policyRevision: 2, previous: "application", next: "direct",
    tabs: 2, downloads: 1 },
};

it("waits for explicit review before opening, leaves the draft on cancel and uses the route revision", async () => {
  const invoke = vi.fn().mockResolvedValueOnce(initial()).mockResolvedValue(preview);
  const openPage = vi.fn().mockRejectedValue(Error("closed"));
  render(<BrowserView active api={{ invoke, openPage }} />);
  const field = await screen.findByTestId("bv2-address") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "example.org" } });
  fireEvent.keyDown(field, { key: "Enter" });
  const modal = await screen.findByTestId("bv2-route-review");
  expect(modal.textContent).toContain("Affected tabs 2");
  expect(modal.textContent).toContain("Active downloads 1");
  expect(modal.textContent).toContain("IP");
  expect(document.activeElement).toBe(screen.getByTestId("bv2-route-cancel"));
  expect(openPage).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("bv2-route-cancel"));
  await waitFor(() => expect(document.activeElement).toBe(field));
  expect(field.value).toBe("example.org");
  expect(openPage).not.toHaveBeenCalled();
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.click(await screen.findByTestId("bv2-route-accept"));
  await waitFor(() => expect(openPage).toHaveBeenCalledOnce());
  expect(openPage.mock.calls[0][0]).toMatchObject({
    identityId: "one", hostInstance: "original", routeRevision: 3, revision: 7, reviewId: "first-window",
  });
});

it("invalidates an open review when the machine preference changes in another window", async () => {
  let update!: () => void;
  const next = initial();
  next.networkStatus!.policyRevision++;
  next.networkStatus!.sandboxPreference = "askEachLaunch";
  const invoke = vi.fn().mockResolvedValueOnce(initial()).mockResolvedValueOnce(preview).mockResolvedValueOnce(next);
  const api: Api = { invoke, openPage: vi.fn(), watchBrowserState: (fn) => { update = fn; return vi.fn(); } };
  render(<BrowserView active api={api} />);
  const field = await screen.findByTestId("bv2-address");
  fireEvent.change(field, { target: { value: "example.org" } });
  fireEvent.keyDown(field, { key: "Enter" });
  await screen.findByTestId("bv2-route-review");
  await act(async () => update());
  await waitFor(() => expect(screen.queryByTestId("bv2-route-review")).toBeNull());
  expect(api.openPage).not.toHaveBeenCalled();
});

it("shows the verified state separately from the next-launch preference", async () => {
  const state = initial();
  const next = structuredClone(state);
  next.networkStatus!.policyRevision++;
  next.networkStatus!.sandboxPreference = "askEachLaunch";
  // Settings also polls browser/state. A slow render must not consume
  // the edit response or turn a later refresh into a non-Promise.
  let current = state;
  const invoke = vi.fn().mockImplementation(async (method: string) => {
    if (method === "browser/edit") current = next;
    else if (method !== "browser/state") throw Error("unexpected request");
    return current;
  });
  const openPage = vi.fn();
  render(<BrowserView active settingsSection="browser-about" api={{ invoke, openPage }} />);
  const button = await screen.findByTestId("bv2-sandbox-prompt");
  expect(button.dataset.value).toBe("always");
  expect(screen.getByTestId("bv2-sandbox-actual").textContent).toContain("Not running");
  fireEvent.click(button);
  fireEvent.click(await screen.findByRole("option", { name: /Ask about/ }));
  await waitFor(() => expect(button.dataset.value).toBe("askEachLaunch"));
  expect(invoke.mock.calls.filter(([method]) => method !== "browser/state")).toEqual([["browser/edit", {
    identityId: "one", hostInstance: "original", revision: 7,
    edit: { action: "setSandboxPrompt", policyRevision: 2, value: "askEachLaunch" },
  }, expect.objectContaining({ signal: expect.any(AbortSignal) })]]);
  expect(screen.getByTestId("bv2-sandbox-actual").textContent).toContain("Not running");
  expect(openPage).not.toHaveBeenCalled();
  expect((screen.getByTestId("bv2-diagnostic-start") as HTMLButtonElement).disabled).toBe(true);
});

it("returns focus to the enabled diagnostic opener even if the next frame precedes the React commit", async () => {
  const state = initial();
  state.networkStatus!.diagnosticAvailable = true;
  state.networkStatus!.capabilities.sandboxDiagnostic = { state: "available" };
  let reject!: (failure: Error) => void;
  const requestDiagnostics = vi.fn(() => new Promise<boolean>((_, fail) => { reject = fail; }));
  render(<BrowserView active settingsSection="browser-about"
    api={{ invoke: vi.fn().mockResolvedValue(state), requestDiagnostics, openPage: vi.fn() }} />);
  const button = await screen.findByTestId("bv2-diagnostic-start") as HTMLButtonElement;
  fireEvent.click(button);
  expect(button).toBeDisabled();
  // Chromium blurs a focused form control when it becomes disabled.
  expect(document.activeElement).toBe(document.body);
  const frame = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
    callback(performance.now());
    return 1;
  });
  try {
    await act(async () => reject(Error("native window unavailable")));
    expect(screen.getByRole("alert")).toHaveTextContent("diagnostic launch failed");
    expect(button).toBeEnabled();
    expect(button).toHaveFocus();
    expect(requestDiagnostics).toHaveBeenCalledOnce();
  } finally {
    frame.mockRestore();
  }
});

it("does not take focus from a later user action when native diagnostics finish", async () => {
  const state = initial();
  state.networkStatus!.diagnosticAvailable = true;
  state.networkStatus!.capabilities.sandboxDiagnostic = { state: "available" };
  let finish!: (opened: boolean) => void;
  const requestDiagnostics = vi.fn(() => new Promise<boolean>((resolve) => { finish = resolve; }));
  render(<BrowserView active settingsSection="browser-about"
    api={{ invoke: vi.fn().mockResolvedValue(state), requestDiagnostics, openPage: vi.fn() }} />);
  const button = await screen.findByTestId("bv2-diagnostic-start");
  fireEvent.click(button);
  const next = screen.getByTestId("bv2-settings-reload");
  next.focus();
  await act(async () => finish(false));
  expect(button).toBeEnabled();
  expect(next).toHaveFocus();
});

it("asks Core for a blank diagnostic window, preserves the normal sandbox and can end only the selected diagnostic", async () => {
  const state = initial();
  state.networkStatus!.diagnosticAvailable = true;
  state.networkStatus!.capabilities.sandboxDiagnostic = { state: "available" };
  state.networkStatus!.identities.one.actualSandbox = "enabled";
  const openPage = vi.fn();
  const requestDiagnostics = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  const current = structuredClone(state);
  current.networkStatus!.diagnostics = { windows: [{ id: "window-one", status: "unsandboxed" }], pendingCleanup: 1 };
  const invoke = vi.fn().mockResolvedValueOnce(state).mockResolvedValueOnce(current).mockResolvedValue(state);
  render(<BrowserView active settingsSection="browser-about" api={{ invoke, requestDiagnostics, openPage }} />);
  const button = await screen.findByTestId("bv2-diagnostic-start") as HTMLButtonElement;
  fireEvent.click(button);
  await waitFor(() => expect(button.disabled).toBe(false));
  expect(button).toHaveFocus();
  expect(requestDiagnostics.mock.calls[0][0]).toEqual({
    identityId: "one", hostInstance: "original", revision: 7, routeRevision: 3,
  });
  expect(invoke).toHaveBeenCalledOnce();
  expect(openPage).not.toHaveBeenCalled();
  fireEvent.click(button);
  expect((await screen.findByTestId("bv2-diagnostic-window")).textContent).toContain("Sandbox off");
  expect(screen.getByTestId("bv2-sandbox-actual").textContent).toContain("Verified on");
  expect(screen.getByTestId("bv2-cleanup-retry").textContent).toContain("Retry");
  fireEvent.click(screen.getByTestId("bv2-diagnostic-stop"));
  await waitFor(() => expect(screen.queryByTestId("bv2-diagnostic-window")).toBeNull());
  expect(button).toHaveFocus();
  expect(invoke.mock.calls[2][1].edit).toEqual({ action: "stopDiagnostic", id: "window-one" });
  expect(openPage).not.toHaveBeenCalled();
});

it("never substitutes a saved proxy for the running route or a device decision for WebRTC", async () => {
  const sample = initial();
  Object.assign(sample.networkStatus!.identities.one, {
    effectiveRoute: "notRunning", resolvedRoute: "proxy", reviewRequired: false,
    denials: [{ id: "a", device: "microphone", origin: "https://work.test", top: "https://work.test" }],
  });
  sample.networkStatus!.capabilities.camera = { state: "denied" };
  sample.networkStatus!.capabilities.screen = { state: "unsupported" };
  render(<BrowserView active settingsSection="browser-network"
    api={{ invoke: vi.fn().mockResolvedValue(sample), openPage: vi.fn() }} />);
  expect((await screen.findByTestId("bv2-effective-route")).textContent).toContain("Not running");
  expect(screen.getByTestId("bv2-resolved-route").textContent).toContain("Proxy");
  expect(screen.getByTestId("bv2-capability-h3").textContent).toContain("No direct retry");
  expect(screen.getByTestId("bv2-capability-transport").textContent).toContain("direct route");
  expect(screen.getByTestId("bv2-capability-rtc").textContent).toContain("Independent");
  fireEvent.click(screen.getByTestId("bv2-browser-data"));
  expect(screen.getByTestId("bv2-capability-screen").textContent).toContain("Unsupported");
  expect(screen.getByTestId("bv2-capability-camera").textContent).toContain("Denied");
  expect(screen.getByTestId("bv2-capability-microphone").textContent).toContain("Blocked sites 1");
});

it("closes an outstanding review if the application or active download count changes", async () => {
  let update!: () => void;
  const state = initial();
  const invoke = vi.fn().mockImplementation(() => Promise.resolve(structuredClone(state)));
  render(<BrowserView active settingsSection="browser-network"
    api={{ invoke, openPage: vi.fn(), watchBrowserState: (fn) => { update = fn; return vi.fn(); } }} />);
  const button = await screen.findByTestId("bv2-proxy-mode");
  for (const field of ["downloads", "application"]) {
    fireEvent.click(button);
    fireEvent.click(await screen.findByRole("option", { name: /Follow application/ }));
    await screen.findByTestId("bv2-route-review");
    if (field === "downloads") state.networkStatus!.identities.one.downloads++;
    else state.networkStatus!.applicationRevision = "43";
    await act(async () => update());
    await waitFor(() => expect(screen.queryByTestId("bv2-route-review")).toBeNull());
    expect(button.dataset.value).toBe("none");
  }
  expect(invoke.mock.calls.every(([method]) => method === "browser/state")).toBe(true);
});

it("retains an independently closed diagnostic warning across ordinary tab changes", async () => {
  const state = initial();
  state.networkStatus!.diagnostics = { windows: [{ id: "native-window", status: "unsandboxed" }], pendingCleanup: 0 };
  const next = initial();
  next.networkStatus!.diagnostics = { windows: [], pendingCleanup: 1 };
  const invoke = vi.fn().mockResolvedValueOnce(state).mockResolvedValue(next);
  render(<BrowserView active api={{ invoke, openPage: vi.fn() }} />);
  expect((await screen.findByTestId("bv2-diagnostic-warning")).textContent).toContain("Separate temporary");
  fireEvent.change(screen.getByTestId("bv2-address"), { target: { value: "original draft" } });
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  fireEvent.click(screen.getByTestId("bv2-diagnostic-stop"));
  await screen.findByTestId("bv2-open-cleanup");
  expect(invoke.mock.calls[1][1].edit).toEqual({ action: "stopDiagnostic", id: "native-window" });
  expect(screen.queryByTestId("bv2-diagnostic-stop")).toBeNull();
  fireEvent.click(screen.getByTestId("bv2-close-tab"));
  expect((screen.getByTestId("bv2-address") as HTMLInputElement).value).toBe("original draft");
});

it("leaves a pending GET dormant until the original user reviews and reopens it", async () => {
  const state = initial();
  state.settings.profile.startup = "autoRestore";
  state.networkStatus!.identities.one.resume = { address: preview.address, id: "pending" };
  const invoke = vi.fn().mockResolvedValueOnce(state).mockResolvedValue(preview);
  const openPage = vi.fn().mockRejectedValue(Error("closed"));
  render(<BrowserView active api={{ invoke, openPage }} />);
  const resume = await screen.findByTestId("bv2-resume-open");
  expect(invoke).toHaveBeenCalledOnce();
  expect(openPage).not.toHaveBeenCalled();
  fireEvent.click(resume);
  fireEvent.click(await screen.findByTestId("bv2-route-cancel"));
  expect(openPage).not.toHaveBeenCalled();
  expect(screen.getByTestId("bv2-resume").textContent).toContain(preview.address);
  fireEvent.click(resume);
  fireEvent.click(await screen.findByTestId("bv2-route-accept"));
  await waitFor(() => expect(openPage).toHaveBeenCalledOnce());
  expect(openPage.mock.calls[0][0]).toMatchObject({
    identityId: "one", address: preview.address, reviewId: preview.review.id,
  });
});

async function reviewedLaunch() {
  const state = initial();
  const policy = state.networkStatus!;
  const route = policy.identities.one;
  route.resolvedRoute = "direct";
  let notify!: () => void;
  let ready!: (value: import("./channel").PageStream) => void;
  const openPage = vi.fn<NonNullable<Api["openPage"]>>(() => new Promise((resolve) => { ready = resolve; }));
  const invoke = vi.fn().mockImplementation(async (method) => {
    if (method === "browser/state") return structuredClone(state);
    if (method === "browser/resolve") return preview;
    throw Error("unexpected edit");
  });
  const api: Api = { invoke, openPage, watchBrowserState: (fn) => { notify = fn; return vi.fn(); } };
  render(<BrowserView active api={api} />);
  const field = await screen.findByTestId("bv2-address");
  fireEvent.change(field, { target: { value: preview.address } });
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.click(await screen.findByTestId("bv2-route-accept"));
  await waitFor(() => expect(openPage).toHaveBeenCalledOnce());
  expect(openPage.mock.calls[0][0]).toMatchObject({
    identityId: "one", reviewId: "first-window", routeRevision: 3, hostInstance: "original",
  });
  // consume_review persists the consent and Core broadcasts the update
  // before the WebSocket receives "ready" from the signed engine.
  policy.policyRevision++;
  route.reviewRequired = false;
  route.tabs++;
  return { policy, route, ready, signal: openPage.mock.calls[0][1], refresh: () => act(async () => notify()), openPage };
}

it("keeps a reviewed page paired through its own policy receipt and subsequent status samples", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const canvas = vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    clearRect: vi.fn(),
  } as unknown as CanvasRenderingContext2D);
  try {
    const { signal, ready, refresh, route, openPage } = await reviewedLaunch();
    await refresh();
    expect(signal.aborted).toBe(false);
    const write = vi.fn();
    const dispose = vi.fn();
    await act(async () => ready({
      owner: { hostInstance: "original", identityId: "one", windowInstance: "main", routeRevision: 3,
        generation: "generation", surfaceId: "surface" },
      listen: () => vi.fn(), write, dispose,
    }));
    const surface = await screen.findByTestId("bv2-surface");
    expect(write).toHaveBeenCalled();
    route.actualSandbox = "enabled";
    route.downloads++;
    await refresh();
    expect(screen.getByTestId("bv2-surface")).toBe(surface);
    expect(dispose).not.toHaveBeenCalled();
    expect(openPage).toHaveBeenCalledOnce();
  } finally {
    canvas.mockRestore();
    vi.unstubAllGlobals();
  }
});

it.each(["policy", "sandbox", "application", "route", "review", "transport"])(
  "cancels a reviewed launch when a different %s change arrives before ready", async (change) => {
    const { policy, route, signal, refresh } = await reviewedLaunch();
    if (change === "policy") policy.policyRevision++;
    if (change === "sandbox") policy.sandboxPreference = "askEachLaunch";
    if (change === "application") policy.applicationRevision = "different";
    if (change === "route") route.routeRevision++;
    if (change === "review") route.reviewRequired = true;
    if (change === "transport") route.resolvedRoute = "proxy";
    await refresh();
    expect(signal.aborted).toBe(true);
    expect(screen.queryByTestId("bv2-surface")).toBeNull();
  },
);
