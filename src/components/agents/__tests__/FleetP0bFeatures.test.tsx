import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
const eventListeners = vi.hoisted(() => new Map<string, (ev: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, cb: (ev: { payload: unknown }) => void) => {
    eventListeners.set(name, cb);
    return () => {
      eventListeners.delete(name);
    };
  }),
}));

function requests(command: string) {
  return invoke.mock.calls.flatMap(([cmd, args]) => {
    const request = args?.request as Request | undefined;
    return cmd === "orchestration_request" && request?.command === command ? [request.params] : [];
  });
}

const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");

beforeEach(() => {
  resetOrchestrationStub();
  eventListeners.clear();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(cleanup);

describe("Fleet P0b approval transfer, real diff review, usage ledger, and event catch-up", () => {
  it("transfers approval ownership to the current detached window and unlocks actions", async () => {
    const snap = await snapshot();
    snap.windowLabel = "detached-2";
    invoke.mockResolvedValueOnce(snap);
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-approval-transfer");
    expect(screen.getByTestId("fleet-approval-allow")).toBeDisabled();

    // After transfer, stub returns updated ownerLabel = detached-2 on refresh.
    const origImpl = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => {
      const res = await origImpl(cmd, args);
      if (cmd === "orchestration_subscribe") {
        return { ...(res as OrchestrationSubscriptionSnapshot), windowLabel: "detached-2" };
      }
      return res;
    });

    fireEvent.click(screen.getByTestId("fleet-approval-transfer"));
    await waitFor(() => expect(screen.getByTestId("fleet-approval-allow")).toBeEnabled());
    expect(requests("approval.transfer")).toEqual([
      { approvalId: "appr-141", newOwnerLabel: "detached-2" },
    ]);
  });

  it("renders rename badge, viewed-blob toggle, outdated snippet compare, and settled follow-up notice", async () => {
    const snap = await snapshot();
    snap.capabilities = ["diff-review", "plan-review"];
    snap.tasks[0].state = "completed";
    snap.tasks[0].review = {
      id: "snap-r2",
      path: "src/payments/callback_v2.ts",
      oldPath: "src/payments/callback.ts",
      baseBlob: "aaa111",
      reviewedBlob: "bbb222",
      viewed: false,
      lines: [
        { line: 1, kind: "ctx", text: "export function handleV2() {" },
        { line: 2, kind: "add", text: "  return idempotent();" },
      ],
    };
    snap.annotations = [
      {
        id: "ann-outdated",
        taskId: "T-141",
        snapshotId: "snap-r1",
        filePath: "src/payments/callback.ts",
        startLine: 42,
        endLine: 42,
        body: "Old anchor changed",
        status: "outdated",
        originalSnippet: "const key = event.id;",
      },
    ];
    invoke.mockResolvedValueOnce(snap);
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-diff-renamed");
    expect(screen.getByTestId("fleet-diff-followup-notice")).toBeInTheDocument();
    expect(screen.getByTestId("fleet-diff-outdated-compare")).toHaveTextContent("const key = event.id;");

    fireEvent.click(screen.getByTestId("fleet-diff-viewed-toggle"));
    await waitFor(() =>
      expect(requests("review.viewed")).toEqual([
        { snapshotId: "snap-r2", reviewedBlob: "bbb222" },
      ]),
    );
  });

  it("queries usage.summary with range/source filters, shows stale pricing retry, and scans authorized dir", async () => {
    const snap = await snapshot();
    snap.capabilities = ["usage-ledger"];
    invoke.mockResolvedValueOnce(snap);
    invoke.mockResolvedValueOnce({
      ok: true,
      requestId: "u1",
      seq: "13",
      result: {
        timezoneOffsetMinutes: 480,
        pricingVersion: "taomni-old-2025",
        pricingStale: true,
        totalNonCachedInput: 10_000,
        totalCacheRead: 2_000,
        totalCacheWrite: 500,
        totalOutput: 1_500,
        totalReasoning: 0,
        totalTokens: 14_000,
        knownEstimatedNanoUsd: "55000000",
        knownEstimatedDisplayUsd: "0.0550",
        knownReportedNanoUsd: "60000000",
        knownReportedDisplayUsd: "0.0600",
        pricingGapCount: 0,
        ambiguousCount: 0,
        advisorRecordCount: 1,
        dailyBuckets: [],
        byModel: [
          {
            model: "claude-sonnet-4",
            records: 2,
            totalTokens: 14_000,
            estimatedNanoUsd: "55000000",
            estimatedDisplayUsd: "0.0550",
            pricingGaps: 0,
          },
        ],
        bySource: [{ source: "claude_jsonl", records: 2, totalTokens: 14_000 }],
      },
    });
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-tab-usage");
    fireEvent.click(screen.getByTestId("fleet-tab-usage"));

    await screen.findByTestId("usage-pricing-stale-banner");
    expect(screen.getByTestId("usage-total-usd")).toHaveTextContent("$0.0550");
    expect(screen.getByTestId("fleet-usage-view")).toHaveTextContent("$0.0600");

    fireEvent.click(screen.getByTestId("usage-pricing-retry"));
    await waitFor(() => expect(requests("usage.pricing_refresh")).toHaveLength(1));

    fireEvent.click(screen.getByTestId("usage-range-30d"));
    fireEvent.change(screen.getByTestId("usage-source-filter"), { target: { value: "codex_jsonl" } });
    await waitFor(() =>
      expect(requests("usage.summary").some((p) => p.source === "codex_jsonl")).toBe(true),
    );

    // Settings modal opt-in usage directory scan.
    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    fireEvent.change(screen.getByTestId("fleet-settings-scan-dir"), {
      target: { value: "/tmp/authorized-claude-logs" },
    });
    fireEvent.click(screen.getByTestId("fleet-settings-scan-run"));
    const scanBanner = await screen.findByTestId("fleet-settings-scan-status");
    // CR-18: must surface Rust `recordsUpserted` (2), never fall back to 0!
    expect(scanBanner).toHaveTextContent("Scanned 1 files (2 records imported)");
    expect(requests("usage.scan")).toEqual([
      { directory: "/tmp/authorized-claude-logs", provider: "auto" },
    ]);

    // CR-19: custom feature proxy mode requires proxyUrl and sends explicit route + endpoint.
    fireEvent.change(screen.getByTestId("fleet-settings-pricing-route"), { target: { value: "custom" } });
    expect(screen.getByTestId("fleet-settings-pricing-refresh")).toBeDisabled();
    fireEvent.change(screen.getByTestId("fleet-settings-pricing-proxy-url"), {
      target: { value: "http://127.0.0.1:7890" },
    });
    fireEvent.change(screen.getByTestId("fleet-settings-pricing-endpoint"), {
      target: { value: "https://pricing.example.test/v1.json" },
    });
    expect(screen.getByTestId("fleet-settings-pricing-refresh")).toBeEnabled();
    fireEvent.click(screen.getByTestId("fleet-settings-pricing-refresh"));
    await waitFor(() =>
      expect(requests("usage.pricing_refresh").some((p) =>
        p.proxyMode === "custom"
        && p.proxyUrl === "http://127.0.0.1:7890"
        && p.endpointUrl === "https://pricing.example.test/v1.json",
      )).toBe(true),
    );
  });

  it("CR-13: handoff confirmation performs strict prepare -> confirm with frozen previewHash and targetThread", async () => {
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-task-item-T-145");
    fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
    await screen.findByTestId("fleet-handoff-approve");
    fireEvent.click(screen.getByTestId("fleet-handoff-approve"));
    await screen.findByTestId("fleet-handoff-confirmed");
    expect(requests("handoff.prepare")).toHaveLength(1);
    const confirmCalls = requests("handoff.confirm");
    expect(confirmCalls).toHaveLength(1);
    expect(confirmCalls[0]).toEqual(expect.objectContaining({
      handoffId: expect.stringMatching(/^ho-stub-/),
      targetThread: "Codex · checkout",
      previewHash: expect.stringMatching(/^sha256-stub-/),
      runId: "run-checkout-2",
      deliveryMode: "native",
    }));
  });

  it("resyncs full snapshot when events.since returns RESYNC_REQUIRED", async () => {
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-task-item-T-141");
    const subCountBefore = invoke.mock.calls.filter(([c]) => c === "orchestration_subscribe").length;

    invoke.mockResolvedValueOnce({
      ok: false,
      requestId: "ev-1",
      error: { code: "RESYNC_REQUIRED", retryable: true, messageKey: "orch.error.resyncRequired" },
    });
    await act(async () => {
      await fleet.getState().syncEventsSince();
    });
    const subCountAfter = invoke.mock.calls.filter(([c]) => c === "orchestration_subscribe").length;
    expect(subCountAfter).toBe(subCountBefore + 1);
  });

  it("CR-03: deduplicates events at or below watermarkSeq and keeps idle polling bounded without feedback loop", async () => {
    const snap = await snapshot();
    snap.capabilities = ["run.plan"];
    snap.watermarkSeq = "25";
    invoke.mockResolvedValueOnce(snap);
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-task-item-T-141");
    await waitFor(() => expect(eventListeners.has("orchestration:event")).toBe(true));

    const emit = eventListeners.get("orchestration:event")!;
    // Stale / duplicate seq <= 25 MUST NOT trigger events.since!
    await act(async () => {
      emit({ payload: { generation: snap.generation, seq: "25" } });
      emit({ payload: { generation: snap.generation, seq: "20" } });
    });
    expect(requests("events.since")).toHaveLength(0);

    // Newer seq > 25 triggers exactly ONE bounded events.since (which does NOT re-trigger itself!).
    invoke.mockResolvedValueOnce({
      ok: true,
      requestId: "ev-2",
      seq: "26",
      result: { events: [] },
    });
    await act(async () => {
      emit({ payload: { generation: snap.generation, seq: "26" } });
    });
    await waitFor(() => expect(requests("events.since")).toHaveLength(1));

    // Resync flag forces full snapshot catch-up after disconnect/lag.
    const subsBefore = invoke.mock.calls.filter(([c]) => c === "orchestration_subscribe").length;
    await act(async () => {
      emit({ payload: { generation: snap.generation, resync: true } });
    });
    await waitFor(() =>
      expect(invoke.mock.calls.filter(([c]) => c === "orchestration_subscribe").length).toBe(subsBefore + 1),
    );
  });
});
