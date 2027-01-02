import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { createSeedState } from "../../../stubs/commands/orchestrationSeed";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { requestId: string; command: string; params: Record<string, unknown> };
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

async function reviewAndConfirm() {
  fireEvent.change(await screen.findByTestId("fleet-handoff-target"), { target: { value: "T-147" } });
  fireEvent.change(screen.getByTestId("fleet-handoff-purpose"), { target: { value: "diagnose" } });
  for (const key of ["operation", "durationBucket", "errorCategory"]) {
    fireEvent.click(screen.getByTestId("fleet-handoff-field-" + key));
  }
  fireEvent.click(screen.getByTestId("fleet-handoff-review"));
  expect(await screen.findByTestId("fleet-handoff-preview")).toHaveTextContent("Codex · T-147");
  expect(requests("handoff.confirm")).toHaveLength(0);
  fireEvent.click(screen.getByTestId("fleet-handoff-approve"));
}

function requests(command: string) {
  return invoke.mock.calls.flatMap(([cmd, args]) => {
    const request = args?.request as Request | undefined;
    return cmd === "orchestration_request" && request?.command === command ? [request.params] : [];
  });
}

const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  eventListeners.clear();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => { cleanup(); vault.setState(vault.getInitialState(), true); });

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

  it("keeps the running import across Settings reopen and waits for the original cancellation receipt", async () => {
    let finishScan: ((result: unknown) => void) | undefined;
    let scanId: string | undefined;
    invoke.mockImplementation(async (cmd, args) => {
      const request = args?.request as (Request & { requestId: string }) | undefined;
      if (cmd === "orchestration_request" && request?.command === "usage.scan") {
        scanId = request.requestId;
        return new Promise((resolve) => { finishScan = resolve; });
      }
      if (cmd === "orchestration_request" && request?.command === "usage.scan_cancel") {
        return { ok: true, requestId: request.requestId, result: { cancelRequested: true } };
      }
      return invokeOrchestration(cmd, args);
    });
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-settings-btn");
    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    fireEvent.change(screen.getByTestId("fleet-settings-scan-dir"), { target: { value: "/tmp/private-fixture" } });
    fireEvent.click(screen.getByTestId("fleet-settings-scan-run"));
    expect(await screen.findByTestId("fleet-settings-scan-cancel")).toBeEnabled();
    expect(screen.getByTestId("fleet-settings-scan-run")).toBeDisabled();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("fleet-settings-modal")).not.toBeInTheDocument());
    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    expect(screen.getByTestId("fleet-settings-scan-dir")).toHaveValue("/tmp/private-fixture");
    expect(screen.getByTestId("fleet-settings-scan-run")).toBeDisabled();
    fireEvent.click(screen.getByTestId("fleet-settings-scan-cancel"));
    await waitFor(() => expect(requests("usage.scan_cancel")).toEqual([{ scanRequestId: scanId }]));
    expect(screen.getByTestId("fleet-settings-scan-cancel")).toBeDisabled();
    expect(screen.queryByTestId("fleet-settings-scan-status")).not.toBeInTheDocument();
    expect(requests("usage.scan")).toHaveLength(1);
    await act(async () => finishScan!({
      ok: true, requestId: scanId, seq: "13", result: { filesScanned: 1, recordsUpserted: 2, cancelled: true },
    }));
    expect(await screen.findByTestId("fleet-settings-scan-status")).toHaveTextContent("Scan cancelled after 1 files (2 records imported)");
    expect(screen.getByTestId("fleet-settings-scan-run")).toBeEnabled();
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

    const current = fleet.getState().usageSummary!;
    act(() => fleet.setState({ usageSummary: { ...current, pricingStale: false, pricingUnverified: true, pricingGapCount: 1 } }));
    expect(screen.getByTestId("usage-pricing-stale-banner")).toHaveTextContent(/unverified|尚未验证/);
    expect(screen.getByTestId("usage-total-usd")).not.toHaveTextContent("$0.0550");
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
    await waitFor(() => expect(screen.getByTestId("fleet-settings-pricing-refresh")).toBeEnabled());
    fireEvent.change(screen.getByTestId("fleet-settings-pricing-endpoint"), { target: { value: "" } });
    fireEvent.click(screen.getByTestId("fleet-settings-pricing-refresh"));
    await waitFor(() => expect(requests("usage.pricing_refresh").at(-1)).toMatchObject({ endpointUrl: null }));
  });

  it("CR-13: handoff confirmation performs strict prepare -> confirm with frozen previewHash and targetThread", async () => {
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-task-item-T-145");
    fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
    await reviewAndConfirm();
    await screen.findByTestId("fleet-handoff-confirmed");
    expect(requests("handoff.prepare")).toHaveLength(1);
    expect(requests("handoff.prepare")[0]).toEqual({
      sourceTaskId: "T-145", sourceRevision: "1", runId: "run-checkout-2",
      targetThread: "T-147", targetRevision: "1", targetDispatch: "new", purpose: "diagnose",
      fields: ["operation", "durationBucket", "errorCategory"],
    });
    const confirmCalls = requests("handoff.confirm");
    expect(confirmCalls).toHaveLength(1);
    expect(confirmCalls[0]).toEqual(expect.objectContaining({
      handoffId: expect.stringMatching(/^ho-[0-9a-f]{32}$/),
      targetThread: "T-147",
      previewHash: expect.stringMatching(/^[a-f0-9]{64}$/),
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

  it("R3-01 & R3-13 & R3-15 & P3: approves/cancels planOnly preview, checks pending handoff without self-acknowledgment, toggles independent P3 switches, and completes desktop mobile verification", async () => {
    // Approval reads the actual fixture, not a modified copy of the first list.
    const state = createSeedState();
    state.tasks[0].planOnly = true;
    state.tasks[0].state = "ready";
    resetOrchestrationStub(state);
    const mobileDevices = [
      {
        device_id: "dev-phone-1",
        label: "Pixel QA",
        capabilities: { observe: true, reply: false, approve: false, operate: false },
        person_verified_at: null as number | null,
      },
    ];
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === "mobile_status") return { enabled: true, address: "http://127.0.0.1:8787", devices: structuredClone(mobileDevices) };
      if (cmd === "mobile_device_set_capabilities") {
        mobileDevices[0].capabilities = args?.capabilities as typeof mobileDevices[0]["capabilities"];
        return mobileDevices[0].capabilities;
      }
      if (cmd === "mobile_device_begin_person_verify") {
        return { device_id: "dev-phone-1", challenge_code: "TAOMNI-778899", expires_in_secs: 60 };
      }
      if (cmd === "mobile_device_verify_person") {
        expect(args?.challengeCode).toBe("TAOMNI-778899");
        mobileDevices[0].person_verified_at = Math.floor(Date.now() / 1000);
        return true;
      }
      if (cmd === "orchestration_subscribe") {
        return { ...await snapshot(), capabilities: ["run.plan", "run.approve", "p3.controls", "usage-ledger"] };
      }
      return invokeOrchestration(cmd, args);
    });

    render(<AgentsPlatformView />);
    // R3-01: Plan approval card displays full bound context and calls run.approve with project + baseRef!
    await screen.findByTestId("fleet-plan-approval-card");
    fireEvent.click(screen.getByTestId("fleet-plan-approve"));
    await waitFor(() =>
      expect(requests("run.approve")).toEqual([
        { runId: "run-billing-1", decision: "approve", approvedScope: ["worktree:read"], expectedProjectId: "billing-api", expectedBaseRef: "main" },
      ]),
    );

    await waitFor(() => expect(fleet.getState().tasks[0].planOnly).toBe(false));
    expect(fleet.getState().error).toBeNull();

    // R3-13 & R4-04: Handoff confirm -> enters pending state and NEVER exposes source-side ack button!
    fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
    await reviewAndConfirm();
    await screen.findByTestId("fleet-handoff-confirmed");
    expect(screen.queryByTestId("fleet-handoff-ack")).toBeNull();
    expect(requests("handoff.ack")).toHaveLength(0);

    // R3-15: Usage refresh button sends empty `{}` params so persisted custom route is never clobbered!
    fireEvent.click(screen.getByTestId("fleet-tab-usage"));
    await waitFor(() => expect(screen.getByTestId("usage-pricing-refresh")).toBeEnabled());
    fireEvent.click(screen.getByTestId("usage-pricing-refresh"));
    await waitFor(() => expect(requests("usage.pricing_refresh")).toEqual([{}]));

    // P3 independent default-OFF switches + Desktop Mobile device capabilities & two-step person verification!
    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    await screen.findByTestId("fleet-p3-controls");
    expect(screen.getByTestId("fleet-p3-ssh-switch")).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("fleet-p3-im-switch")).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("fleet-p3-mcp-switch")).toHaveAttribute("aria-checked", "false");

    fireEvent.click(screen.getByTestId("fleet-p3-mcp-switch"));
    await waitFor(() => expect(screen.getByTestId("fleet-p3-mcp-switch")).toHaveAttribute("aria-checked", "true"));
    expect(screen.getByTestId("fleet-p3-ssh-switch")).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("fleet-p3-im-switch")).toHaveAttribute("aria-checked", "false");

    await screen.findByTestId("fleet-mobile-device-dev-phone-1");
    fireEvent.click(screen.getByTestId("fleet-mobile-cap-dev-phone-1-approve"));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("mobile_device_set_capabilities", {
        deviceId: "dev-phone-1",
        capabilities: { observe: true, reply: false, approve: true, operate: false },
      }),
    );
    fireEvent.click(screen.getByTestId("fleet-mobile-begin-verify-dev-phone-1"));
    await screen.findByTestId("fleet-mobile-challenge-dev-phone-1");
    fireEvent.click(screen.getByTestId("fleet-mobile-confirm-verify-dev-phone-1"));
    await screen.findByTestId("fleet-mobile-verified-dev-phone-1");
  });

  it("R4-01: hides model fleet-plan-approve for Taomni Built-in plans while preserving cancel", async () => {
    const snap = await snapshot();
    snap.capabilities = ["run.plan", "run.approve", "local.inspect"];
    snap.runs[0].leadAgent = "Taomni Built-in";
    snap.tasks[0].agentId = "Taomni Built-in";
    snap.tasks[0].planOnly = true;
    snap.tasks[0].state = "ready";
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === "orchestration_subscribe") return snap;
      return invokeOrchestration(cmd, args);
    });

    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-plan-approval-card");
    expect(screen.queryByTestId("fleet-plan-approve")).toBeNull();
    expect(screen.getByTestId("fleet-plan-cancel")).toBeInTheDocument();
  });

  it("R4-11 & R4-12: operates SSH env registration, IM template-repo policy, and External MCP status/grant/revoke UI", async () => {
    render(<AgentsPlatformView />);
    await screen.findByTestId("fleet-settings-btn");
    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    await screen.findByTestId("fleet-p3-controls");

    // 1. Enable SSH & register pinned SSH environment
    fireEvent.click(screen.getByTestId("fleet-p3-ssh-switch"));
    await screen.findByTestId("fleet-p3-ssh-panel");
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-env-id"), { target: { value: "prod-ssh-1" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-host"), { target: { value: "10.0.0.8" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-port"), { target: { value: "2222" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-account"), { target: { value: "taomni-worker" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-fingerprint"), { target: { value: "SHA256:abcdef1234567890" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-root"), { target: { value: "/srv/taomni/wt" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-vault-ref"), { target: { value: "vault:ssh-prod-key" } });
    fireEvent.change(screen.getByTestId("fleet-p3-ssh-executor-path"), { target: { value: "/opt/taomni/bin/taomni-remote-exec" } });
    fireEvent.click(screen.getByTestId("fleet-p3-ssh-register"));
    await screen.findByTestId("fleet-p3-ssh-item-prod-ssh-1");
    expect(requests("ssh.env_register")).toMatchObject([
      {
        envId: "prod-ssh-1",
        host: "10.0.0.8",
        port: 2222,
        restrictedAccount: "taomni-worker",
        credentialVaultRef: "vault:ssh-prod-key",
        remoteExecutorPath: "/opt/taomni/bin/taomni-remote-exec",
      },
    ]);

    // 2. Enable IM & save policy with explicit template-to-repo binding
    fireEvent.click(screen.getByTestId("fleet-p3-im-switch"));
    await screen.findByTestId("fleet-p3-im-panel");
    fireEvent.change(screen.getByTestId("fleet-p3-im-channels"), { target: { value: "oc_eng" } });
    fireEvent.change(screen.getByTestId("fleet-p3-im-senders"), { target: { value: "ou_ask" } });
    fireEvent.change(screen.getByTestId("fleet-p3-im-approvers"), { target: { value: "ou_appr" } });
    fireEvent.change(screen.getByTestId("fleet-p3-im-templates"), { target: { value: "triage" } });
    fireEvent.change(screen.getByTestId("fleet-p3-im-template-repos"), { target: { value: "triage=/srv/repos/payments" } });
    fireEvent.click(screen.getByTestId("fleet-p3-im-save"));
    await screen.findByTestId("fleet-p3-im-item-pol-feishu");
    expect(requests("im.policy_set")).toMatchObject([
      {
        id: "pol-feishu",
        platform: "feishu",
        templateRepos: { triage: "/srv/repos/payments" },
      },
    ]);

    // 3. Enable External MCP -> shows loopback status -> issue grant (one-time token) -> dismiss -> revoke!
    fireEvent.click(screen.getByTestId("fleet-p3-mcp-switch"));
    await screen.findByTestId("fleet-p3-mcp-panel");
    await waitFor(() =>
      expect(screen.getByTestId("fleet-p3-mcp-status")).toHaveTextContent("127.0.0.1:"),
    );
    fireEvent.change(screen.getByTestId("fleet-p3-mcp-subject"), { target: { value: "ide-helper" } });
    fireEvent.change(screen.getByTestId("fleet-p3-mcp-mode"), { target: { value: "supervised" } });
    fireEvent.change(screen.getByTestId("fleet-p3-mcp-run-ids"), { target: { value: "run-billing-1" } });
    fireEvent.change(screen.getByTestId("fleet-p3-mcp-project-roots"), { target: { value: "/srv/repos/payments" } });
    fireEvent.click(screen.getByTestId("fleet-p3-mcp-issue"));
    const tokenBanner = await screen.findByTestId("fleet-p3-mcp-token-once");
    expect(tokenBanner).toHaveTextContent("taomni_mcp_once_");
    fireEvent.click(screen.getByTestId("fleet-p3-mcp-token-dismiss"));
    expect(screen.queryByTestId("fleet-p3-mcp-token-once")).toBeNull();

    const revokeBtn = await screen.findByTestId(/^fleet-p3-mcp-revoke-/);
    fireEvent.click(revokeBtn);
    await waitFor(() => expect(requests("mcp.grant_revoke")).toHaveLength(1));
    await waitFor(() => expect(screen.queryByTestId(/^fleet-p3-mcp-revoke-/)).toBeNull());

    // A failed status refresh must not masquerade as a stopped server or permit
    // issuance based on stale status. A subsequent successful read restores it.
    const original = invoke.getMockImplementation()!;
    let failStatus = true;
    invoke.mockImplementation(async (cmd, args) => {
      if ((args?.request as Request)?.command === "mcp.server_status" && failStatus) {
        failStatus = false;
        throw new Error("disconnected");
      }
      return original(cmd, args);
    });
    fireEvent.change(screen.getByTestId("fleet-p3-mcp-subject"), { target: { value: "retry" } });
    fireEvent.change(screen.getByTestId("fleet-p3-mcp-run-ids"), { target: { value: "run-billing-1" } });
    fireEvent.click(screen.getByTestId("fleet-p3-mcp-refresh"));
    await waitFor(() => {
      expect(screen.getByTestId("fleet-p3-mcp-status")).not.toHaveTextContent("127.0.0.1:");
      expect(screen.getByTestId("fleet-p3-mcp-issue")).toBeDisabled();
    });
    fireEvent.click(screen.getByTestId("fleet-p3-mcp-refresh"));
    await waitFor(() => {
      expect(screen.getByTestId("fleet-p3-mcp-status")).toHaveTextContent("127.0.0.1:");
      expect(screen.getByTestId("fleet-p3-mcp-issue")).toBeEnabled();
    });
    expect(requests("mcp.grant_create")).toHaveLength(1);
  });
});

it("shows the native catalog and host probe without dispatching unverified adapters", async () => {
  const snap = await snapshot();
  snap.capabilities = ["run.plan", "run.tools"];
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    const request = args?.request as Request | undefined;
    if (request?.command === "agent.catalog") return { ok: true, requestId: request.requestId, result: { agents: [
      { id: "p", name: "Preview only", tier: "tier3", transport: "pty", support: "unverified", executionBoundary: "not_dispatchable" },
      { id: "codex", name: "Codex", tier: "tier1", transport: "json_rpc", support: "supported", executionBoundary: "managed_prerequisites" },
      { id: "builtin-llm", name: "Taomni Built-in", tier: "tier1", transport: "builtin", support: "supported", executionBoundary: "local_inspection" },
    ] } };
    if (request?.command === "platform.probe") return { ok: true, requestId: request.requestId, result: { probe: {
      platform: "linux-x86_64", evidenceVersion: "probe.linux-bwrap.v3", processTreeControl: "unverified",
      filesystemSandbox: "supported", networkIsolation: "unverified",
    } } };
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("agents-dispatch-open"));
  fireEvent.click(await screen.findByTestId("fleet-catalog-check"));
  const catalog = await screen.findByTestId("fleet-catalog");
  expect(catalog).toHaveTextContent("Preview only");
  expect(catalog).toHaveTextContent("Not dispatchable");
  expect(catalog).toHaveTextContent("Requires managed isolation and credentials");
  expect(catalog).toHaveTextContent("Local inspection only");
  expect(catalog).toHaveTextContent("probe.linux-bwrap.v3");
  expect(requests("agent.catalog")).toHaveLength(1);
  expect(requests("platform.probe")).toHaveLength(1);
  expect(screen.getByTestId("fleet-new-run-agent")).not.toHaveTextContent("Preview only");
  expect(requests("run.plan")).toHaveLength(0);
});

it("binds a transfer decision to the exact offer and opens the corresponding run", async () => {
  const snap = await snapshot();
  snap.windowLabel = "main";
  const task = snap.tasks.find((row) => row.runId !== "run-billing-1")!;
  const run = snap.runs.find((row) => row.id === task.runId)!;
  run.mobileHandover = { id: "m1", targetDir: "/tmp/checkout", state: "pending", expires: Date.now() + 300000 };
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    if ((args?.request as Request)?.command === "handover.decide") {
      snap.runs = snap.runs.map((row) => row.id === run.id
        ? { ...row, mobileHandover: { ...row.mobileHandover!, state: "accepted" } }
        : row);
      return { ok: true, result: { id: "m1", state: "accepted", runId: run.id } };
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-transfer-accept"));
  await waitFor(() => expect(fleet.getState().selectedTaskId).toBe(task.id));
  expect(requests("handover.decide")).toEqual([{ id: "m1", targetDir: "/tmp/checkout", decision: "accepted", runId: run.id }]);
  expect(screen.queryByTestId("fleet-transfer")).toBeNull();
});

it("selects the reservation mode explicitly and cancels a reviewed commit without side effects", async () => {
  const snap = await snapshot();
  snap.windowLabel = "main";
  snap.capabilities = ["run.tools"];
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    const req = args?.request as Request;
    if (req?.command === "budget.set") return { ok: true, requestId: req.requestId, seq: "42",
      result: { scopeKey: req.params.scopeKey, limitNano: req.params.limitNano } };
    if (req?.command === "pr.delivery") return { ok: true, result: {
      id: "op1", preview: { head: "head", step: "commit", tree: "tree", files: ["hello.txt"] },
    } };
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.change(await screen.findByTestId("fleet-limit"), { target: { value: "1" } });
  fireEvent.change(screen.getByTestId("fleet-turn-limit"), { target: { value: "2" } });
  expect(screen.getByTestId("fleet-budget-set")).toBeDisabled();
  fireEvent.change(screen.getByTestId("fleet-turn-limit"), { target: { value: "0.25" } });
  fireEvent.change(screen.getByTestId("fleet-turn-mode"), { target: { value: "reserve" } });
  fireEvent.click(screen.getByTestId("fleet-budget-set"));
  await screen.findByTestId("fleet-tools-result");
  expect(requests("budget.set")).toEqual([expect.objectContaining({
    limitNano: "1000000000", turnNano: "250000000", turnMode: "reserve",
  })]);
  expect(screen.getByTestId("fleet-review-commit")).toBeDisabled();
  fireEvent.change(screen.getByTestId("fleet-delivery-title"), { target: { value: "变".repeat(81) } });
  expect(screen.getByTestId("fleet-review-commit")).toBeDisabled();
  fireEvent.change(screen.getByTestId("fleet-delivery-title"), { target: { value: "  Reviewed title  " } });
  fireEvent.click(screen.getByTestId("fleet-review-commit"));
  expect(await screen.findByTestId("fleet-delivery-preview")).toHaveTextContent("hello.txt");
  fireEvent.click(screen.getByTestId("fleet-delivery-discard"));
  expect(requests("pr.delivery")[0].title).toBe("Reviewed title");
  expect(requests("pr.delivery").map((p) => p.mode)).toEqual(["preview"]);
});

it("offers a phone continuation to the selected authorized device and accepts three distinct models", async () => {
  const snap = await snapshot();
  snap.windowLabel = "main";
  snap.capabilities = ["run.tools", "race.create"];
  snap.runs[0].projectId = "/qa/projects/race-start";
  snap.runs[0].state = "active";
  snap.runs[0].leadAgent = "Codex";
  snap.tasks[0].planOnly = false;
  snap.tasks[0].requestedScope = ["worktree:read", "worktree:write"];
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    if (cmd === "mobile_status") return { enabled: true, address: null, devices: [
      { device_id: "phone-a", label: "Observe only", capabilities: { observe: true, operate: false } },
      { device_id: "phone-b", label: "Authorized phone", capabilities: { observe: true, operate: true } },
    ] };
    const request = args?.request as Request | undefined;
    if (request?.command === "handover.decide") return { ok: true, result: { id: "offer-1" } };
    if (request?.command === "race.create") return { ok: true, requestId: request.requestId, seq: "77", result: { raceId: "race-1" } };
    return invokeOrchestration(cmd, args);
  });
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  await screen.findByRole("option", { name: "Authorized phone" });
  expect(screen.queryByRole("option", { name: "Observe only" })).toBeNull();
  const offer = screen.getByTestId("fleet-transfer-offer");
  expect(offer).toBeDisabled();
  fireEvent.change(screen.getByTestId("fleet-transfer-device"), { target: { value: "phone-b" } });
  fireEvent.click(offer);
  await waitFor(() => expect(requests("handover.decide")).toEqual([{
    decision: "offer", deviceId: "phone-b", runId: snap.runs[0].id, targetDir: snap.runs[0].projectId,
  }]));
  const race = screen.getByTestId("fleet-race-create");
  const textarea = screen.getByLabelText(/Two or three model IDs|每行一个模型 ID/);
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "0.5" } });
  fireEvent.change(screen.getByTestId("fleet-race-limit"), { target: { value: "0.5" } });
  fireEvent.change(textarea, { target: { value: "Codex\ncodex\nClaude Code" } });
  expect(race).toBeDisabled();
  fireEvent.change(textarea, { target: { value: "codex:gpt-5-codex\nclaude-code:claude-sonnet-4-5\nacp:gemini-2.5-pro" } });
  expect(race).toBeEnabled();
  fireEvent.click(race);
  expect(requests("race.create")).toEqual([]);
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-race-error")).not.toHaveTextContent("race-1");
  await waitFor(() => expect(requests("race.create")).toEqual([expect.objectContaining({
    models: ["codex:gpt-5-codex", "claude-code:claude-sonnet-4-5", "acp:gemini-2.5-pro"], perModelBudgetNano: "500000000",
  })]));
});

it("blocks grants when status is unknown and rechecks the exact target after share or revoke", async () => {
  const snap = await snapshot();
  snap.windowLabel = "main";
  snap.capabilities = ["run.tools"];
  snap.tasks[0].dispatchState = "active";
  snap.tasks[0].requestedScope = ["redis.info_readonly"];
  let statusAvailable = false;
  let pending = false;
  let revokeAuditFailed = false;
  let resolveOld: ((value: unknown) => void) | undefined;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    if (cmd === "mobile_status") return { enabled: false, address: null, devices: [] };
    const request = args?.request as Request | undefined;
    if (request?.command === "domain.execute") {
      const action = request.params.action;
      if (action === "session.grant.status") {
        if (!statusAvailable) return { ok: false };
        if (request.params.targetSessionId === "old-session") {
          return new Promise((resolve) => { resolveOld = resolve; });
        }
        return { ok: true, result: { pending } };
      }
      if (action === "redis.info_readonly") {
        pending = true;
        return { ok: true, result: { version: "7.1" } };
      }
      if (action === "session.grant.revoke") {
        pending = false;
        return revokeAuditFailed ? { ok: false, error: { messageKey: "orch.error.storeBusy" } }
          : { ok: true, result: { revoked: true } };
      }
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  const input = await screen.findByTestId("fleet-grant-session");
  const button = screen.getByTestId("fleet-grant-version");
  const share = /Share verified Redis version|一次性授权/;
  const withdraw = /Withdraw Redis version grant|撤回 Redis 版本授权/;
  expect(button).toBeDisabled();
  fireEvent.change(input, { target: { value: "session-a" } });
  await screen.findByTestId("fleet-grant-status");
  expect(button).toHaveTextContent(/Refresh|刷新/);
  fireEvent.click(button);
  await screen.findByTestId("fleet-grant-status");
  expect(requests("domain.execute").every((p) => p.action === "session.grant.status")).toBe(true);

  statusAvailable = true;
  fireEvent.change(input, { target: { value: "old-session" } });
  await waitFor(() => expect(resolveOld).toBeDefined());
  expect(button).toBeDisabled();
  fireEvent.change(input, { target: { value: "session-b" } });
  await waitFor(() => { expect(button).toBeEnabled(); expect(button).toHaveTextContent(share); });
  await act(async () => { resolveOld?.({ ok: true, result: { pending: true } }); });
  expect(button).toHaveTextContent(share);

  fireEvent.click(button);
  await waitFor(() => expect(button).toHaveTextContent(withdraw));
  expect(requests("domain.execute").filter((p) => p.action === "redis.info_readonly")).toEqual([{
    action: "redis.info_readonly", engine: "redis", humanConfirmed: true, targetSessionId: "session-b",
    grantRunId: snap.runs[0].id, grantDispatchId: snap.tasks[0].activeDispatchId,
  }]);
  fireEvent.click(button);
  await waitFor(() => { expect(button).toBeEnabled(); expect(button).toHaveTextContent(share); });
  expect(requests("domain.execute").filter((p) => p.action === "session.grant.revoke")).toEqual([{
    action: "session.grant.revoke", humanConfirmed: true, targetSessionId: "session-b",
    grantRunId: snap.runs[0].id, grantDispatchId: snap.tasks[0].activeDispatchId,
  }]);

  fireEvent.click(button);
  await waitFor(() => expect(button).toHaveTextContent(withdraw));
  revokeAuditFailed = true;
  fireEvent.click(button);
  await waitFor(() => { expect(button).toBeEnabled(); expect(button).toHaveTextContent(share); });
  expect(screen.getByRole("alert")).toHaveTextContent("orch.error.storeBusy");
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
});

it("binds recurring runs to an independent budget and reports unconfirmed funding", async () => {
  const snap = await snapshot();
  snap.windowLabel = "main";
  snap.capabilities = ["run.tools"];
  snap.runs[0].state = "active";
  snap.runs[0].leadAgent = "Codex";
  snap.tasks[0].planOnly = false;
  snap.tasks[0].requestedScope = ["worktree:read", "worktree:write"];
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    const request = args?.request as Request | undefined;
    if (request?.command === "trigger.register") {
      return { ok: true, result: { triggerId: request.params.id, budgetReady: false } };
    }
    if (request?.command === "budget.set") {
      return { ok: true, result: request.params };
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  const cron = screen.getByRole("button", { name: /Enable recurring runs|为此目标启用定时运行/ });
  fireEvent.change(screen.getByPlaceholderText("0 9 * * *"), { target: { value: "* * * * *" } });
  expect(cron).toBeDisabled();
  const triggerScope = "trigger:cron-" + snap.runs[0].id;
  fireEvent.change(screen.getByTestId("fleet-budget-target"), { target: { value: "trigger" } });
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "1" } });
  fireEvent.change(screen.getByTestId("fleet-turn-limit"), { target: { value: "2" } });
  expect(cron).toBeDisabled();
  fireEvent.change(screen.getByTestId("fleet-turn-limit"), { target: { value: "0.25" } });
  fireEvent.change(screen.getByTestId("fleet-turn-mode"), { target: { value: "reserve" } });
  expect(cron).toBeEnabled();
  fireEvent.click(screen.getByTestId("fleet-budget-set"));
  await waitFor(() => expect(requests("budget.set")).toEqual([{ scopeKey: triggerScope, limitNano: "1000000000" }]));
  await waitFor(() => expect(cron).toBeEnabled());
  fireEvent.click(cron);
  expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("BlockedBudget");
  expect(requests("trigger.register")).toEqual([expect.objectContaining({
    budgetScopeKey: triggerScope, estimatedTurnNano: "250000000",
    turnMode: "reserve", strictBudget: true,
  })]);
});
