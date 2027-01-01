import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { approveDocument, type DocumentPreview, type WorkspacePreview } from "../../../lib/orchestration/acpDocument";
import { textApproval, workspacePeer, type AcpPeer } from "../../../lib/orchestration/acpPeer";
import type { OrchestrationRun, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { publicTextFixture } from "../../../stubs/commands/orchestrationAcpDocument";
import { useAcpDocument } from "../FleetAcpDocument";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const href = window.location.href;
const locale = getLocale();
const picker = "orchestration_acp_document";
const plans = [
  ["Windows single", "acp-text", "windows-lpac-text-v1", "d"],
  ["macOS single", "acp-macos", "macos-wasi-text-v1", "e"],
  ["Linux single", "acp-linux", "linux-bwrap-text-v1", "3"],
  ["Windows group", "acp-text", "windows-lpac-workspace-v1", "9"],
  ["macOS group", "acp-macos", "macos-wasi-workspace-v1", "8"],
  ["Linux group", "acp-linux-workspace", "linux-bwrap-workspace-v1", "4"],
] as const;
const file = (name: string) => screen.getByTestId("fleet-acp-file-" + name);
const select = () => fireEvent.click(file("choose"));
const dismissals = () => invoke.mock.calls.flatMap(([command, args]) =>
  command === picker && args.request.dismiss ? [args.request] : []);
const run: OrchestrationRun = {
  id: "run", state: "active", projectId: "/public", baseRef: "main", objective: "Read example",
  leadAgent: "acp-v2", policyVersion: "supervised.v1", createdAtMs: 100,
};
let panel: ReturnType<typeof useAcpDocument>;
function Review() {
  const task = fleet((s) => s.tasks[0]);
  const peer = fleet((s) => s.acpV2Peer);
  const project = fleet((s) => s.runs[0]?.projectId);
  panel = useAcpDocument(task, project, textApproval(task, peer)?.peerRef, false);
  return panel.control;
}

function open(fixture = "acp-text", isolation: AcpPeer["isolation"] = "windows-lpac-text-v1", digit = "d") {
  const peerRef = digit.repeat(64);
  const peer: AcpPeer = { name: "review", version: "1.0", peerRef, isolation,
    ...(isolation === "linux-bwrap-workspace-v1" ? { inlineWorkspace: true } : {}) };
  const workspace = workspacePeer(peer);
  const task: OrchestrationTask = {
    id: "task", runId: run.id, agentId: run.leadAgent, planOnly: true, state: "ready",
    title: "Analyze", branch: "main", attemptCount: 0, retryFailureStreak: 0, revision: "1",
    requestedScope: ["worktree:read"], createdAtMs: 110, updatedAtMs: 110, acpTextPeerRef: peerRef,
  };
  window.history.replaceState({}, "", "/?document=1&fleetFixture=" + fixture + (workspace ? "&workspace=1" : ""));
  fleet.setState({ connected: true, selectedTaskId: task.id, windowLabel: "main", subscriptionId: "first",
    generation: "generation", acpV2Peer: peer, runs: [run], tasks: [task], page: "feed",
    capabilities: ["run.approve", "run.plan", "acp.document", ...(workspace ? ["acp.workspaceSnapshot"] : []),
      ...(peer.inlineWorkspace ? ["acp.linuxWorkspace"] : [])] });
  const target = { generation: "generation", runId: run.id, taskId: task.id, peerRef };
  const sample = () => publicTextFixture({ request: target }, target) as DocumentPreview | WorkspacePreview;
  invoke.mockImplementation(async (name, { request }) => {
    if (name !== picker) throw new Error("Unexpected operation");
    return request.dismiss ? { dismissed: true } : sample();
  });
  const mounted = render(<Review />);
  return { task, target, sample, workspace, ...mounted };
}

async function approve(workspace = false) {
  select();
  if (workspace) {
    for (const number of [1, 2]) fireEvent.click(await screen.findByTestId("fleet-acp-workspace-row-" + number));
    fireEvent.click(screen.getByTestId("fleet-acp-workspace-confirm"));
  } else fireEvent.click(await screen.findByTestId("fleet-acp-file-confirm"));
  expect(panel.decision).toBeDefined();
  expect(panel.missing).toBe(false);
  return panel.decision!;
}

function invalid() {
  expect(screen.queryByText(/Public sample/)).toBeNull();
  expect(file("error")).toHaveAttribute("role", "alert");
  expect(panel.decision).toBeUndefined();
  expect(panel.missing).toBe(true);
}

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", href);
});

it.each(plans)("retires a %s approval on subscription replacement and permits a fresh selection", async (
  _name, fixture, isolation, digit,
) => {
  const { task, target, workspace } = open(fixture, isolation, digit);
  const decision = await approve(workspace);
  const epoch = vault.getState().securityEpoch;
  expect(approveDocument(decision, target, task.revision, epoch, workspace)).toBeTruthy();
  act(() => fleet.setState({ subscriptionId: "second" }));
  invalid();
  expect(approveDocument(decision, target, task.revision, epoch, workspace)).toBeNull();
  expect(dismissals()).toEqual([{ ...target, dismiss: decision.review }]);
  const next = await approve(workspace);
  expect(next.review).not.toBe(decision.review);
  expect(approveDocument(next, target, task.revision, epoch, workspace)).toBeTruthy();
  expect(dismissals()).toHaveLength(1);
});

it.each(["permission", "approve", "snapshot", "inline", "Vault", "hidden", "project", "branch", "objective",
  "task", "new run", "disconnect", "sibling", "duplicate run", "dispatch", "version", "peer", "settings", "Vault state", "error", "loading"])(
  "cannot revive a confirmed Linux group after a transient change of %s", async (change) => {
    const { task, target } = open("acp-linux-workspace", "linux-bwrap-workspace-v1", "4");
    const decision = await approve(true);
    const state = fleet.getState();
    const security = vault.getState();
    const drop = (key: string) => fleet.setState({ capabilities: state.capabilities.filter((cap) => cap !== key) });
    act(() => {
      switch (change) {
        case "permission": drop("acp.document"); break;
        case "approve": drop("run.approve"); break;
        case "snapshot": drop("acp.workspaceSnapshot"); break;
        case "inline": drop("acp.linuxWorkspace"); break;
        case "Vault": vault.setState({ state: "locked" }); break;
        case "Vault state": vault.setState({ state: "empty" }); break;
        case "error": fleet.setState({ error: "orch.error.resyncRequired" }); break;
        case "loading": fleet.setState({ loading: true }); break;
        case "hidden": {
          const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
          document.dispatchEvent(new Event("visibilitychange"));
          hidden.mockRestore();
          document.dispatchEvent(new Event("visibilitychange"));
          break;
        }
        case "project": fleet.setState({ runs: [{ ...run, projectId: "/changed" }] }); break;
        case "branch": fleet.setState({ runs: [{ ...run, baseRef: "other" }] }); break;
        case "objective": fleet.setState({ runs: [{ ...run, objective: "different" }] }); break;
        case "task": fleet.setState({ selectedTaskId: "other" }); break;
        case "new run": fleet.setState({ newRunOpen: true }); break;
        case "disconnect": fleet.setState({ connected: false }); break;
        case "sibling": fleet.setState({ tasks: [task, { ...task, id: "another" }] }); break;
        case "duplicate run": fleet.setState({ runs: [run, { ...run }] }); break;
        case "dispatch": fleet.setState({ tasks: [{ ...task, activeDispatchId: "other" }] }); break;
        case "version": fleet.setState({ acpV2Peer: { ...state.acpV2Peer!, version: "2.0" } }); break;
        case "peer": fleet.setState({ acpV2Peer: null }); break;
        case "settings": fleet.setState({ settingsOpen: true }); break;
      }
      fleet.setState(state, true);
      vault.setState(security, true);
    });
    invalid();
    expect(dismissals()).toEqual([{ ...target, dismiss: decision.review }]);
    fireEvent.click(file("remove"));
    expect(panel.missing).toBe(false);
    expect(dismissals()).toHaveLength(1);
  },
);


it("rejects a captured confirmation before IPC in the same render batch as a brief authority loss", async () => {
  const { target, task } = open();
  const decision = await approve();
  const epoch = vault.getState().securityEpoch;
  const state = fleet.getState();
  let submitted!: Promise<boolean>;
  act(() => {
    fleet.setState({ subscriptionId: "replacement" });
    fleet.setState(state, true);
    submitted = fleet.getState().approvePlan(run.id, "approve", run.projectId, run.baseRef, ["worktree:read"],
      undefined, decision);
  });
  expect(await submitted).toBe(false);
  expect(approveDocument(decision, target, task.revision, epoch)).toBeNull();
  expect(invoke.mock.calls.some(([name]) => name === "orchestration_request")).toBe(false);
  expect(dismissals()).toEqual([{ ...target, dismiss: decision.review }]);
});

it("keeps an unchanged pending single plan through equivalent updates without forwarding the local check", async () => {
  const { target, task } = open();
  const pending: OrchestrationTask = { ...task, state: "pending" };
  act(() => fleet.setState({ tasks: [pending] }));
  const decision = await approve();
  const epoch = vault.getState().securityEpoch;
  act(() => fleet.setState({ runs: [{ ...run }], tasks: [{ ...pending }], watermarkSeq: "9" }));
  expect(file("confirm")).toBeChecked();
  const payload = approveDocument(decision, target, task.revision, epoch);
  expect(payload).toEqual({ review: decision.review, confirmed: true, digest: decision.digest });
  expect(payload).not.toHaveProperty("current");
  expect(approveDocument({ ...decision, current: () => false }, target, task.revision, epoch)).toBeNull();
  const detached = { ...decision, current: undefined };
  expect(approveDocument(detached as unknown as typeof decision, target, task.revision, epoch)).toBeNull();
  fireEvent.click(file("confirm"));
  expect(approveDocument(decision, target, task.revision, epoch)).toBeNull();
  fireEvent.click(file("confirm"));
  expect(approveDocument(decision, target, task.revision, epoch)).toBeNull();
  expect(approveDocument(panel.decision!, target, task.revision, epoch)).toEqual(payload);
  expect(dismissals()).toHaveLength(0);
});

it.each([true, false])("a late picker cannot dismiss a newer approval, including a repeated ticket = %s", async (repeated) => {
  const { sample, target } = open();
  const late = sample();
  const fresh = repeated ? { ...sample(), review: late.review } : sample();
  let send!: (result: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { send = resolve; }));
  select();
  expect(panel.picking).toBe(true);
  act(() => fleet.setState({ subscriptionId: "new" }));
  invalid();
  invoke.mockResolvedValueOnce(fresh);
  const decision = await approve();
  expect(decision.review).toBe(fresh.review);
  await act(async () => { send(late); });
  expect(panel.decision?.review).toBe(fresh.review);
  expect(file("confirm")).toBeChecked();
  expect(dismissals()).toEqual(repeated ? [] : [{ ...target, dismiss: late.review }]);
});

it("keeps one exact withdrawal when identity changes during removal", async () => {
  const { target, unmount } = open("acp-macos", "macos-wasi-workspace-v1", "8");
  const decision = await approve(true);
  let release!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { release = () => resolve({ dismissed: true }); }));
  fireEvent.click(file("remove"));
  expect(panel.picking).toBe(true);
  act(() => fleet.setState({ subscriptionId: "another" }));
  await act(async () => { release(); });
  invalid();
  unmount();
  expect(dismissals()).toEqual([{ ...target, dismiss: decision.review }]);
});

it("drops an outstanding single-file response after closing the original review", async () => {
  const { sample, target, unmount } = open("acp-linux", "linux-bwrap-text-v1", "3");
  const late = sample();
  let release!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { release = () => resolve(late); }));
  select();
  unmount();
  await act(async () => { release(); });
  await waitFor(() => expect(dismissals()).toEqual([{ ...target, dismiss: late.review }]));
});

it("withdraws a prior group when another run opens and keeps cancellation of a fresh picker usable", async () => {
  const { target } = open("acp-text", "windows-lpac-workspace-v1", "9");
  const decision = await approve(true);
  act(() => fleet.getState().setNewRunOpen(true));
  expect(screen.queryByText(/Public sample/)).toBeNull();
  act(() => fleet.getState().setNewRunOpen(false));
  invalid();
  expect(dismissals()).toEqual([{ ...target, dismiss: decision.review }]);
  invoke.mockResolvedValueOnce(null);
  await act(async () => { select(); });
  expect(panel.missing).toBe(false);
  expect(panel.decision).toBeUndefined();
  expect(file("choose")).toBeEnabled();
  expect(dismissals()).toHaveLength(1);
});

it("allows offline review in both native Vault states but requires fresh decisions on each transition", async () => {
  const { target, task } = open();
  const epoch = vault.getState().securityEpoch;
  const first = await approve();
  act(() => vault.setState({ state: "empty" }));
  invalid();
  const empty = await approve();
  expect(approveDocument(empty, target, task.revision, epoch)).toBeTruthy();
  expect(approveDocument(first, target, task.revision, epoch)).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  invalid();
  expect(approveDocument(empty, target, task.revision, epoch)).toBeNull();
  const fresh = await approve();
  expect(approveDocument(fresh, target, task.revision, epoch)).toBeTruthy();
  expect(dismissals()).toEqual([{ ...target, dismiss: first.review }, { ...target, dismiss: empty.review }]);
});

it("hides an old attachment during sync errors and waits for explicit removal to allow text only", async () => {
  const { target, task } = open();
  const decision = await approve();
  act(() => fleet.setState({ error: "orch.error.resyncRequired" }));
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  expect(screen.queryByTestId("fleet-acp-file-preview")).toBeNull();
  expect(panel.missing).toBe(true);
  expect(approveDocument(decision, target, task.revision, vault.getState().securityEpoch)).toBeNull();
  act(() => fleet.setState({ error: null }));
  invalid();
  fireEvent.click(file("remove"));
  expect(panel.missing).toBe(false);
  expect(panel.decision).toBeUndefined();
  expect(dismissals()).toEqual([{ ...target, dismiss: decision.review }]);
});
