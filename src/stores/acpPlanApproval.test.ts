import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { acknowledgedDocument, type DocumentDecision } from "../lib/orchestration/acpDocument";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const scope = ["worktree:read"];
const peer = { name: "offline", version: "1.0", peerRef: "d".repeat(64), isolation: "windows-lpac-text-v1" as const };
const run = { id: "run", leadAgent: "acp-v2", projectId: "/example", baseRef: "main", objective: "Read",
  state: "active" as const, createdAtMs: 41, policyVersion: "v1" };
const task = { id: "task", runId: run.id, title: "Read", agentId: run.leadAgent, branch: "topic", state: "ready" as const,
  planOnly: true, attemptCount: 0, retryFailureStreak: 0, createdAtMs: 42, updatedAtMs: 42, revision: "1",
  acpTextPeerRef: peer.peerRef, requestedScope: scope };
const snap = { tasks: [task], runs: [run], capabilities: ["run.plan", "run.approve"], windowLabel: "main", generation: "profile",
  subscriptionId: "sub", watermarkSeq: "41", approvals: [], questions: [], settings: { maxConcurrentSlots: 4,
    activeSlots: 0, acpV2Peer: peer } };
const approved = { ...snap, tasks: [{ ...task, planOnly: false, revision: "2" }], watermarkSeq: "42", subscriptionId: "new" };
const receipt = { runId: run.id, decision: "approve", affectedTasks: 1 };
const approve = (attachment?: DocumentDecision) =>
  fleet.getState().approvePlan(run.id, "approve", run.projectId, run.baseRef, scope, undefined, attachment);
const cancel = () => fleet.getState().approvePlan(run.id, "cancel", run.projectId, run.baseRef);
const calls = () => invoke.mock.calls.filter(([, args]) => args?.request?.command === "run.approve");
const reply = (requestId: string) => ({ requestId, ok: true, seq: "42", result: receipt, next: "observe_run" });
const document = (): DocumentDecision => ({ runId: run.id, taskId: task.id, generation: snap.generation,
  peerRef: peer.peerRef, revision: task.revision, epoch: vault.getState().securityEpoch, current: () => true,
  digest: "a".repeat(64), review: "12345678-0000-4000-8000-000000000000", confirmed: true, expiresAtMs: Date.now() + 119_000 });

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), ...snap, acpV2Peer: peer, selectedTaskId: task.id, connected: true }, true);
  invoke.mockReset().mockResolvedValue(true);
});

afterEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

it("never treats a file receipt as approval for an empty selection", () => {
  expect(acknowledgedDocument(receipt, undefined)).toBe(true);
  expect(acknowledgedDocument({ ...receipt, acpDocumentReviewed: true }, undefined)).toBe(false);
  expect(acknowledgedDocument({ ...receipt, acpDocumentReviewed: false }, undefined)).toBe(false);
});

it.each(["empty", "unlocked"] as const)("keeps the original text-only option with an %s Vault", async (state) => {
  vault.setState({ state });
  invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId)).mockResolvedValueOnce(approved);
  expect(await approve()).toBe(true);
  expect(calls()).toHaveLength(1);
  expect(calls()[0][1].request.params).toEqual({ runId: run.id, decision: "approve", expectedProjectId: run.projectId,
    expectedBaseRef: run.baseRef, approvedScope: scope, acpPeerRef: peer.peerRef });
  expect(fleet.getState().tasks[0].planOnly).toBe(false);
  expect(await approve()).toBe(false);
  expect(await cancel()).toBe(false);
  expect(calls()).toHaveLength(1);
});

it.each(["file", "request", "next", "seq", "stale", "overflow", "extra", "mixed", "run", "decision", "count", "ipc"])(
  "requires an exact receipt, keeping raw %s diagnostics private until readback", async (kind) => {
    invoke.mockImplementationOnce(async (_, { request }) => {
      const value = reply(request.requestId);
      switch (kind) {
        case "file": return { ...value, result: { ...receipt, acpDocumentReviewed: true } };
        case "request": return { ...value, requestId: "other" };
        case "next": return { ...value, next: "plan_cancelled" };
        case "seq": return { ...value, seq: "042" };
        case "stale": return { ...value, seq: "41" };
        case "overflow": return { ...value, seq: "18446744073709551616" };
        case "extra": return { ...value, result: { ...receipt, directoryApproved: true } };
        case "mixed": return { ...value, error: { messageKey: "/private/example" } };
        case "run": return { ...value, result: { ...receipt, runId: "other" } };
        case "decision": return { ...value, result: { ...receipt, decision: "cancel" } };
        case "count": return { ...value, result: { ...receipt, affectedTasks: 2 } };
        default: throw new Error("/private/example");
      }
    });
    expect(await approve()).toBe(false);
    expect(fleet.getState().error).toBe("orch.error.acpUnsynchronized");
    expect(await approve()).toBe(false);
    expect(invoke).toHaveBeenCalledTimes(1);
    invoke.mockResolvedValueOnce(approved);
    await fleet.getState().refresh();
    expect(calls()).toHaveLength(1);
    expect(fleet.getState().tasks[0].planOnly).toBe(false);
  });

it("checks the current principal, root, grant and project before sending an empty selection", async () => {
  const original = fleet.getState();
  for (const change of [
    { selectedTaskId: "other" }, { subscriptionId: null }, { capabilities: ["run.plan"] }, { settingsOpen: true },
    { runs: [run, run] }, { runs: [{ ...run, leadAgent: "Codex" }] }, { runs: [{ ...run, state: "frozen" as const }] },
    { tasks: [task, { ...task, id: "other", planOnly: false }] }, { tasks: [{ ...task, parentTaskId: "other" }] },
    { tasks: [{ ...task, activeDispatchId: "other" }] }, { tasks: [{ ...task, attemptCount: 1 }] },
    { loading: true }, { error: "offline" }, { page: "usage" as const }, { watermarkSeq: "01" },
  ]) {
    fleet.setState({ ...original, ...change }, true);
    expect(await approve()).toBe(false);
  }
  fleet.setState(original, true);
  expect(await original.approvePlan(run.id, "approve", "other", run.baseRef, scope)).toBe(false);
  expect(await original.approvePlan(run.id, "approve", run.projectId, "other", scope)).toBe(false);
  vault.setState({ transitionPending: true });
  expect(await approve()).toBe(false);
  expect(calls()).toHaveLength(0);
});

it.each(["subscription", "task", "peer", "window", "vault", "capability", "generation", "selection", "page"])(
  "does not let a transient %s change transfer an approval to the restored view", async (kind) => {
    let resolve!: () => void;
    invoke.mockImplementationOnce((_, { request }) => new Promise((done) => { resolve = () => done(reply(request.requestId)); }));
    const pending = approve();
    const original = fleet.getState();
    const security = vault.getState();
    switch (kind) {
      case "task": fleet.setState({ tasks: [{ ...task, revision: "2" }] }); break;
      case "selection": fleet.setState({ selectedTaskId: null }); break;
      case "subscription": fleet.setState({ subscriptionId: "other" }); break;
      case "peer": fleet.setState({ acpV2Peer: { ...peer, name: "new" } }); break;
      case "window": fleet.setState({ windowLabel: "other" }); break;
      case "capability": fleet.setState({ capabilities: [] }); break;
      case "generation": fleet.setState({ generation: "next" }); break;
      case "page": fleet.setState({ settingsOpen: true }); break;
      default: vault.setState({ requiresUnlock: true });
    }
    vault.setState(security, true);
    fleet.setState(original, true);
    resolve();
    expect(await pending).toBe(false);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(await approve()).toBe(false);
    invoke.mockResolvedValueOnce({ ...snap, subscriptionId: "current" });
    await fleet.getState().refresh();
    expect(calls()).toHaveLength(1);
    invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId)).mockResolvedValueOnce(approved);
    expect(await approve()).toBe(true);
  });

it("quarantines an earlier response when another task is current", async () => {
  let resolve!: () => void;
  invoke.mockImplementationOnce((_, { request }) => new Promise((done) => { resolve = () =>
    done({ ...reply(request.requestId), result: {} }); }));
  const pending = approve();
  fleet.setState({ selectedTaskId: "other" });
  resolve();
  expect(await pending).toBe(false);
  expect(fleet.getState().error).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("blocks duplicate submits and cannot reapprove a known receipt through a temporary list gap", async () => {
  let resolve!: () => void;
  invoke.mockImplementationOnce((_, { request }) => new Promise((done) => { resolve = () => done(reply(request.requestId)); }))
    .mockResolvedValueOnce({ ...snap, tasks: [], subscriptionId: "missing" });
  const pending = approve();
  expect(await approve()).toBe(false);
  expect(await cancel()).toBe(false);
  resolve();
  expect(await pending).toBe(true);
  invoke.mockResolvedValueOnce({ ...snap, subscriptionId: "older" });
  await fleet.getState().refresh();
  expect(await approve()).toBe(false);
  expect(await cancel()).toBe(false);
  expect(calls()).toHaveLength(1);
});

it.each(["file", "workspace", "mixed", "count", "reference", "nested", "changed"])(
  "binds the exact approved attachment to its receipt (%s)", async (kind) => {
    const workspace = kind !== "file" && kind !== "mixed";
    const isolation = workspace ? "windows-lpac-workspace-v1" : peer.isolation;
    fleet.setState({ acpV2Peer: { ...peer, isolation },
      capabilities: [...snap.capabilities, "acp.document", "acp.workspaceSnapshot"] });
    const reviewRef = "a".repeat(64);
    const selection = document();
    if (workspace) selection.workspace = { reviewRef, entries: [1, 2].map((ordinal) =>
      ({ ordinal, digest: "a".repeat(64), confirmed: true as const })) };
    invoke.mockImplementationOnce(async (_, { request }) => {
      const files = kind === "count" ? 3 : 2;
      const reference = kind === "reference" || kind === "changed" ? "b".repeat(64) : reviewRef;
      if (kind === "changed") selection.workspace!.reviewRef = reference;
      return { ...reply(request.requestId), result: { ...receipt, acpDocumentReviewed: true,
        ...(kind === "file" ? {} : { acpWorkspaceReviewed: { files, reviewRef: reference,
          ...(kind === "nested" ? { unrequested: "extra" } : {}) } }) } };
    }).mockResolvedValueOnce(approved);
    const accepted = kind === "file" || kind === "workspace";
    expect(await approve(selection)).toBe(accepted);
    expect(calls()).toHaveLength(1);
    expect(fleet.getState().error).toBe(accepted ? null : "orch.error.acpUnsynchronized");
  });

it("losing document access drops the response even when the same grant returns immediately", async () => {
  const capabilities = [...snap.capabilities, "acp.document"];
  fleet.setState({ capabilities });
  invoke.mockImplementationOnce(async (_, { request }) => {
    fleet.setState({ capabilities: snap.capabilities });
    fleet.setState({ capabilities });
    return { ...reply(request.requestId), result: { ...receipt, acpDocumentReviewed: true } };
  });
  expect(await approve(document())).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(fleet.getState().error).toBeNull();
  expect(await approve()).toBe(false);
});

it("never uses a read started before receipt failure to rearm approval", async () => {
  let finishApproval!: () => void;
  let finishRead!: () => void;
  invoke.mockImplementationOnce((_, { request }) => new Promise((done) => { finishApproval = () =>
    done({ ...reply(request.requestId), result: {} }); }))
    .mockImplementationOnce(() => new Promise((done) => { finishRead = () => done({ ...snap, subscriptionId: "early" }); }));
  const pending = approve();
  const reading = fleet.getState().refresh();
  finishApproval();
  expect(await pending).toBe(false);
  finishRead();
  await reading;
  expect(await approve()).toBe(false);
  expect(calls()).toHaveLength(1);
  invoke.mockResolvedValueOnce({ ...snap, subscriptionId: "early" });
  await fleet.getState().refresh();
  expect(await approve()).toBe(false);
  invoke.mockResolvedValueOnce({ ...snap, subscriptionId: "fresh" });
  await fleet.getState().refresh();
  invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId)).mockResolvedValueOnce(approved);
  expect(await approve()).toBe(true);
});

it("keeps a verified rejection recoverable by the original human without replaying the document", async () => {
  fleet.setState({ capabilities: [...snap.capabilities, "acp.document"] });
  invoke.mockImplementationOnce(async (_, { request }) => ({ ok: false, requestId: request.requestId,
    error: { code: "PREVIEW_STALE", retryable: false, messageKey: "orch.error.acpDocumentChanged" } }));
  expect(await approve(document())).toBe(false);
  expect(fleet.getState().error).toBe("orch.error.acpDocumentChanged");
  invoke.mockResolvedValueOnce({ ...snap, subscriptionId: "new" });
  await fleet.getState().refresh();
  expect(calls()).toHaveLength(1);
  invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId)).mockResolvedValueOnce(approved);
  expect(await approve()).toBe(true);
  expect(calls()[1][1].request.params).not.toHaveProperty("acpDocumentReview");
});
