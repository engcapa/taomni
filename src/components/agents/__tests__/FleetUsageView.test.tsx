import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalUrl = window.location.href;
const originalLocale = getLocale();

beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset();
  setLocale("en");
});

afterEach(() => {
  cleanup();
  setLocale(originalLocale);
  window.history.replaceState({}, "", originalUrl);
});

function nativeSummary(byModel: unknown[], pricingGapCount: number) {
  return {
    ok: true, requestId: "usage-fixture", seq: "13",
    result: {
      timezoneOffsetMinutes: 0,
      pricingVersion: "reference-fixture",
      pricingStale: false,
      pricingUnverified: true,
      totalNonCachedInput: 900,
      totalCacheRead: 100,
      totalCacheWrite: 0,
      totalOutput: 200,
      totalReasoning: 0,
      totalTokens: 1200,
      knownEstimatedNanoUsd: "55000000",
      knownEstimatedDisplayUsd: "0.0550",
      knownReportedNanoUsd: "60000000",
      knownReportedDisplayUsd: "0.0600",
      pricingGapCount,
      ambiguousCount: 0,
      advisorRecordCount: 0,
      dailyBuckets: [],
      byModel,
      bySource: [{ source: "codex_jsonl", records: 2, totalTokens: 1200 }],
    },
  };
}

function renderSummary(response: ReturnType<typeof nativeSummary>) {
  fleet.setState({ page: "usage", connected: true, capabilities: ["usage-ledger"] });
  invoke.mockResolvedValueOnce(response);
  render(<FleetUsageView tasks={[]} />);
}

describe("Fleet usage pricing evidence", () => {
  it("renders the canonical Core model breakdown and never calls an unverified price a known total", async () => {
    renderSummary(nativeSummary([
      { model: "gpt-5-codex", records: 1, totalTokens: 900, estimatedNanoUsd: "55000000", estimatedDisplayUsd: "0.0550", pricingGaps: 1 },
      { model: "claude-sonnet-4", records: 1, totalTokens: 300, estimatedNanoUsd: "0", estimatedDisplayUsd: "0.0000", pricingGaps: 0 },
    ], 1));

    const codex = await screen.findByRole("row", { name: /gpt-5-codex/ });
    expect(within(codex).getAllByRole("cell").map((cell) => cell.textContent)).toEqual(["gpt-5-codex", "1", "900", "—"]);
    expect(within(screen.getByRole("row", { name: /claude-sonnet-4/ })).getAllByRole("cell").at(-1)).toHaveTextContent("$0.0000");
    expect(screen.getByTestId("usage-total-usd")).toHaveTextContent("—");
    expect(screen.getByTestId("usage-pricing-stale-banner")).toHaveTextContent("unverified");
    expect(screen.getByTestId("fleet-usage-view")).toHaveTextContent("Provider reported: $0.0600");
    act(() => setLocale("zh-CN"));
    expect(screen.getByTestId("usage-pricing-stale-banner")).toHaveTextContent("此价格来源尚未验证");
  });

  it("keeps legacy Core model tokens visible but does not trust an estimate without gap evidence", async () => {
    renderSummary(nativeSummary([
      { model: "gpt-5-codex", records: 2, tokens: 1200, estimatedUsd: "0.0550" },
    ], 1));

    const row = await screen.findByRole("row", { name: /gpt-5-codex/ });
    expect(within(row).getAllByRole("cell").map((cell) => cell.textContent)).toEqual(["gpt-5-codex", "2", (1200).toLocaleString(), "—"]);
    expect(screen.getByTestId("usage-total-usd")).toHaveTextContent("—");
    expect(screen.getByTestId("fleet-usage-view")).toHaveTextContent("Provider reported: $0.0600");
  });

  it("uses the case-scoped browser ledger fixture through the actual Fleet entry point", async () => {
    window.history.replaceState({}, "", "/?fleetFixture=usage-pricing");
    invoke.mockImplementation(invokeOrchestration);
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
    expect(await screen.findByTestId("usage-pricing-stale-banner")).toHaveTextContent("unverified");
    expect(screen.getByTestId("usage-total-usd")).toHaveTextContent("—");
    expect(screen.getByTestId("fleet-usage-view")).toHaveTextContent("Provider reported: $0.6000");
    expect(within(screen.getByRole("row", { name: /claude-sonnet-4/ })).getAllByRole("cell").at(-1)).toHaveTextContent("—");
    fireEvent.change(screen.getByTestId("usage-source-filter"), { target: { value: "codex_jsonl" } });
    const codex = await screen.findByRole("row", { name: /gpt-5-codex/ });
    expect(within(codex).getAllByRole("cell").at(-1)).toHaveTextContent("—");
  });
});

describe("Signed turn statement import", () => {
  beforeEach(() => {
    fleet.setState({ page: "usage", generation: "browser-stub-gen-1", subscriptionId: "first" });
    vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  });
  afterEach(() => vault.setState(vault.getInitialState(), true));
  const payload = { receiptId: "test", revision: 2, totalNano: "30", dispatchId: "d1" };
  const statement = JSON.stringify({ payload: JSON.stringify(payload), signatureHex: "a".repeat(128) });

  it("rejects bad format locally, blocks IME submission, and distinguishes a hold from settlement", async () => {
    fleet.setState({ capabilities: ["usage-ledger"], connected: true, windowLabel: "main" });
    let reply = { ...payload, held: true };
    const imports: unknown[] = [];
    invoke.mockImplementation(async (cmd, args) => {
      if (args?.request?.command === "usage.billing_import") {
        imports.push(args.request.params);
        return { ok: true, requestId: args.request.requestId, result: reply };
      }
      return invokeOrchestration(cmd, args);
    });
    render(<FleetUsageView tasks={[]} />);
    const field = screen.getByTestId("usage-billing-statement");
    const submit = screen.getByTestId("usage-billing-import");
    fireEvent.change(field, { target: { value: "incorrect" } });
    expect(submit).toBeDisabled();
    fireEvent.keyDown(field, { key: "Escape" });
    expect(field).toHaveValue("");
    fireEvent.change(field, { target: { value: statement } });
    fireEvent.keyDown(field, { key: "Enter", isComposing: true });
    expect(imports).toHaveLength(0);
    fireEvent.keyDown(field, { key: "Enter" });
    expect(submit).toBeDisabled();
    await screen.findByText(/remains on hold/);
    expect(field).toHaveValue("");
    expect(imports).toEqual([{ statement }]);
    reply = { ...payload, held: false, dispatchId: "other" };
    fireEvent.change(field, { target: { value: statement } });
    fireEvent.click(submit);
    await screen.findByText(/Statement not confirmed/);
    expect(field).toHaveValue(statement);
    reply = { ...payload, held: false };
    fireEvent.click(submit);
    await screen.findByText(/budget reconciled/);
    expect(field).toHaveValue("");
  });

  it("keeps signed data out of detached windows and drops late results across profile changes", async () => {
    fleet.setState({ capabilities: ["usage-ledger"], connected: true, windowLabel: "detached" });
    let resolve!: (value: unknown) => void;
    invoke.mockImplementation((cmd, args) => args?.request?.command === "usage.billing_import"
      ? new Promise((done) => { resolve = done; }) : invokeOrchestration(cmd, args));
    render(<FleetUsageView tasks={[]} />);
    expect(screen.queryByTestId("usage-billing-statement")).toBeNull();
    act(() => fleet.setState({ windowLabel: "main" }));
    fireEvent.change(screen.getByTestId("usage-billing-statement"), { target: { value: statement } });
    fireEvent.click(screen.getByTestId("usage-billing-import"));
    act(() => fleet.setState({ generation: "new-profile" }));
    await act(async () => resolve({ ok: true, result: { ...payload, held: false } }));
    expect(screen.getByTestId("usage-billing-statement")).toHaveValue("");
    expect(screen.queryByText(/budget reconciled/)).toBeNull();
  });
});
