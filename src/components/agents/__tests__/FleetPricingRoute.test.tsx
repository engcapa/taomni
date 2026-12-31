import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { FleetSettingsModal } from "../FleetSettingsModal";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const legacy = "taomni.fleet.pricingRoute";
const id = (name: string) => screen.getByTestId("fleet-settings-pricing-" + name);
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const settings = () => render(<FleetSettingsModal maxConcurrentSlots={2} onClose={() => {}} onSave={async () => false} />);
const ledger = ["usage-ledger"];
const receipt = { proxyMode: "custom", directMode: false, pricingVersion: "fixture-1", modelCount: 2,
  remoteFetched: true, preservedTrustedTable: false };
const calls = (command = "usage.pricing_refresh") => invoke.mock.calls
  .map(([, input]) => input?.request).filter((r) => r?.command === command);
const proxy = "http://127.0.0.1:7890";
const endpoint = "https://pricing.example.test/price.json";
function draft() {
  change("route", "custom");
  change("proxy-url", proxy);
  change("endpoint", endpoint);
}

beforeEach(() => {
  setLocale("en");
  localStorage.removeItem(legacy);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), connected: true, generation: "g", subscriptionId: "sub",
    capabilities: ledger, settingsOpen: true, windowLabel: "main" }, true);
  invoke.mockReset().mockImplementation(async (_, input) => ({
    ok: true, requestId: input?.request?.requestId, result: receipt,
  }));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.removeItem(legacy);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

it("retires the old URL cache without loading it and retains no drafts across reopen", () => {
  localStorage.setItem(legacy, JSON.stringify({ proxyMode: "custom", proxyUrl: proxy, endpointUrl: endpoint }));
  const view = settings();
  expect(localStorage.getItem(legacy)).toBeNull();
  expect(id("route")).toHaveValue("saved");
  draft();
  expect(localStorage.getItem(legacy)).toBeNull();
  change("route", "direct");
  change("route", "custom");
  expect(id("proxy-url")).toHaveValue("");
  view.unmount();
  settings();
  expect(id("route")).toHaveValue("saved");
  change("route", "custom");
  expect(id("endpoint")).toHaveValue("");
  expect(id("proxy-url")).toHaveValue("");
  expect(calls()).toHaveLength(0);
});

it("can edit without persistent browser storage", async () => {
  vi.spyOn(Storage.prototype, "removeItem").mockImplementation(() => { throw new Error("disabled"); });
  settings();
  draft();
  fireEvent.click(id("refresh"));
  await waitFor(() => expect(id("refresh")).toBeEnabled());
  expect(calls().map((r) => r.params)).toEqual([{ proxyMode: "custom", directMode: false, proxyUrl: proxy, endpointUrl: endpoint }]);
  expect(calls("usage.summary")).toHaveLength(1);
});

it("reuses Core's stored route without replacing it on settings reopen", async () => {
  settings();
  fireEvent.click(id("refresh"));
  await waitFor(() => expect(id("refresh")).toBeEnabled());
  expect(calls().map((r) => r.params)).toEqual([{}]);
});

it.each([
  ["proxy-url", "http://name:example@proxy.example.test"],
  ["proxy-url", "socks5://proxy.example.test:1080/private"],
  ["proxy-url", "http://proxy.example.test?private"],
  ["proxy-url", "http://proxy.example.test#private"],
  ["proxy-url", "http://proxy.example.test:0"],
  ["endpoint", "https://name:example@pricing.example.test/path"],
  ["endpoint", "https://pricing.example.test?private"],
  ["endpoint", "https://pricing.example.test/#private"],
  ["endpoint", "http://pricing.example.test/path"],
  ["endpoint", "file:///fixture.json"],
])("keeps invalid or private %s input outside IPC for %s", (name, value) => {
  settings();
  draft();
  change(name, value);
  expect(id("refresh")).toBeDisabled();
  fireEvent.click(id("refresh"));
  expect(calls()).toHaveLength(0);
  expect(localStorage.getItem(legacy)).toBeNull();
});

function revoke(reason: string) {
  if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (reason === "vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else {
    const before = fleet.getState();
    fleet.setState(reason === "subscription" ? { subscriptionId: "replacement" }
      : reason === "window" ? { windowLabel: "other" }
      : reason === "closed" ? { settingsOpen: false } : { capabilities: [] });
    fleet.setState({ subscriptionId: before.subscriptionId, windowLabel: "main",
      settingsOpen: before.settingsOpen, capabilities: ledger });
  }
}
for (const reason of ["vault", "subscription", "window", "closed", "hidden", "ledger"]) {
  it("rejects an old settings click and clears private fields on same-turn " + reason + " loss", () => {
    settings();
    draft();
    const refresh = id("refresh");
    act(() => { revoke(reason); refresh.click(); });
    expect(calls()).toHaveLength(0);
    expect(id("route")).toHaveValue("saved");
    change("route", "custom");
    expect(id("proxy-url")).toHaveValue("");
    expect(id("endpoint")).toHaveValue("");
  });

  it("does not read another ledger after an accepted refresh outlives " + reason, async () => {
    let finish!: () => void;
    settings();
    draft();
    invoke.mockImplementationOnce((_, { request }) => new Promise((resolve) => {
      finish = () => resolve({ ok: true, requestId: request.requestId, result: receipt });
    }));
    fireEvent.click(id("refresh"));
    expect(calls()).toHaveLength(1);
    await act(async () => { revoke(reason); finish(); });
    expect(calls("usage.summary")).toHaveLength(0);
    expect(fleet.getState().error).toBeNull();
    expect(id("refresh")).toBeEnabled();
  });
}

it("requires the main unlocked window for both usage refresh controls", async () => {
  fleet.setState({ page: "usage", settingsOpen: false });
  invoke.mockResolvedValue({ ok: false });
  render(<FleetUsageView tasks={[]} />);
  const refresh = screen.getByTestId("usage-pricing-refresh");
  await waitFor(() => expect(refresh).toBeEnabled());
  act(() => { revoke("vault"); refresh.click(); });
  expect(calls()).toHaveLength(0);
  act(() => vault.setState({ requiresUnlock: true }));
  expect(screen.getByTestId("usage-pricing-refresh")).toBeDisabled();
});

it.each([{ modelCount: 0 }, { modelCount: 4097 }, { directMode: true }, { proxyMode: "settings" },
  { remoteFetched: false }, { preservedTrustedTable: true }, { pricingVersion: "" }, { leaked: "private" },
  { wrongRequest: true }])("does not accept a mismatched price receipt %j", async (patch) => {
  settings();
  draft();
  invoke.mockImplementationOnce(async (_, { request }) => ({
    ok: true, requestId: "wrongRequest" in patch ? "wrong" : request.requestId,
    result: "wrongRequest" in patch ? receipt : { ...receipt, ...patch },
  }));
  fireEvent.click(id("refresh"));
  await waitFor(() => expect(id("refresh")).toBeEnabled());
  expect(calls("usage.summary")).toHaveLength(0);
  expect(screen.getByText(/could not confirm/i)).toBeInTheDocument();
  expect(document.body).not.toHaveTextContent("private");
});

it("retains only a matching trusted response and drops a prior result when a draft changes", async () => {
  settings();
  change("route", "settings");
  invoke.mockImplementationOnce(async (_, { request }) => ({
    ok: true, requestId: request.requestId,
    result: { ...receipt, proxyMode: "settings", remoteFetched: false, preservedTrustedTable: true },
  }));
  fireEvent.click(id("refresh"));
  expect(await screen.findByText(/kept the existing verified/i)).toBeInTheDocument();
  expect(calls()[0].params).toEqual({ proxyMode: "settings", directMode: false, endpointUrl: null });
  change("endpoint", endpoint);
  expect(screen.queryByText(/kept the existing verified/i)).toBeNull();
});

it("never forwards an exception containing a service address to the app banner", async () => {
  settings();
  draft();
  invoke.mockRejectedValueOnce(new Error("diagnostic " + endpoint));
  fireEvent.click(id("refresh"));
  expect(await screen.findByText(/could not confirm/i)).toBeInTheDocument();
  expect(fleet.getState().error).toBeNull();
  expect(document.body).not.toHaveTextContent(endpoint);
  expect(calls()).toHaveLength(1);
  expect(calls("usage.summary")).toHaveLength(0);
});

it("does not send duplicate explicit changes in the same turn", async () => {
  settings();
  draft();
  const submit = id("refresh");
  await act(async () => { submit.click(); submit.click(); });
  expect(calls()).toHaveLength(1);
});

it.each(["socks5h://proxy.example.test:1080", "http://[::1]:7890", "https://proxy.example.test/"])(
  "accepts a simple proxy %s with a loopback HTTP endpoint", (value) => {
    settings();
    draft();
    change("proxy-url", value);
    change("endpoint", "http://[::1]:8081/feed.json");
    expect(id("refresh")).toBeEnabled();
  },
);
