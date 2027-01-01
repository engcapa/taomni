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
  const invoke = vi.fn().mockResolvedValueOnce(state).mockResolvedValueOnce(next);
  const openPage = vi.fn();
  render(<BrowserView active settingsSection="browser-about" api={{ invoke, openPage }} />);
  const button = await screen.findByTestId("bv2-sandbox-prompt");
  expect(button.dataset.value).toBe("always");
  expect(screen.getByTestId("bv2-sandbox-actual").textContent).toContain("Not running");
  fireEvent.click(button);
  fireEvent.click(await screen.findByRole("option", { name: /Ask about/ }));
  await waitFor(() => expect(button.dataset.value).toBe("askEachLaunch"));
  expect(invoke.mock.calls[1][1]).toEqual({
    identityId: "one", hostInstance: "original", revision: 7,
    edit: { action: "setSandboxPrompt", policyRevision: 2, value: "askEachLaunch" },
  });
  expect(openPage).not.toHaveBeenCalled();
  expect((screen.getByTestId("bv2-diagnostic-start") as HTMLButtonElement).disabled).toBe(true);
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
  expect(invoke.mock.calls[2][1].edit).toEqual({ action: "stopDiagnostic", id: "window-one" });
  expect(openPage).not.toHaveBeenCalled();
});
