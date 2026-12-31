import { useVaultStore as vault } from "./vaultStore";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { usageSummaryFixture } from "../stubs/commands/orchestrationUsage";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

beforeEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ connected: true, generation: "profile-1", windowLabel: "main", subscriptionId: "sub",
    settingsOpen: true, capabilities: ["usage-ledger"] });
  invoke.mockReset();
});

afterEach(() => vault.setState(vault.getInitialState(), true));

describe("pricing refresh response ownership", () => {
  it("does not publish an older route's delayed error after a newer refresh", async () => {
    const old = deferred<unknown>();
    invoke
      .mockReturnValueOnce(old.promise)
      .mockImplementationOnce(async (_, { request }) => ({
        ok: true, requestId: request.requestId, result: { proxyMode: "direct", directMode: true,
          modelCount: 1, pricingVersion: "table", remoteFetched: false, preservedTrustedTable: false },
      }))
      .mockResolvedValueOnce({ ok: true, result: usageSummaryFixture({}) });
    const previous = fleet.getState().refreshUsagePricing({
      proxyMode: "direct", endpointUrl: "https://old.example.test/prices",
    });
    expect(await fleet.getState().refreshUsagePricing({
      proxyMode: "direct", endpointUrl: "",
    })).toBe(true);
    old.resolve({ ok: false, error: { messageKey: "orch.error.pricingRefreshSuperseded" } });
    expect(await previous).toBe(false);
    expect(fleet.getState().error).toBeNull();
  });

  it("keeps the newest usage filter when an earlier summary resolves late", async () => {
    const old = deferred<unknown>();
    invoke
      .mockReturnValueOnce(old.promise)
      .mockResolvedValueOnce({ ok: true, result: usageSummaryFixture({ source: "codex_jsonl" }) });
    const previous = fleet.getState().fetchUsageSummary("7d", "all");
    await fleet.getState().fetchUsageSummary("30d", "codex_jsonl");
    old.resolve({ ok: true, result: usageSummaryFixture({}) });
    expect(await previous).toBeNull();
    expect(fleet.getState().usageSummary?.bySource[0].source).toBe("codex_jsonl");
    expect(fleet.getState().usageRange).toBe("30d");
  });

  it("invalidates pending usage results when the view is disposed", async () => {
    const old = deferred<unknown>();
    invoke.mockReturnValueOnce(old.promise);
    const previous = fleet.getState().fetchUsageSummary();
    expect(fleet.getState().usageLoading).toBe(true);
    await fleet.getState().dispose();
    expect(fleet.getState().usageLoading).toBe(false);
    old.resolve({ ok: true, result: usageSummaryFixture({}) });
    expect(await previous).toBeNull();
    expect(fleet.getState().usageSummary).toBeNull();
  });
});
