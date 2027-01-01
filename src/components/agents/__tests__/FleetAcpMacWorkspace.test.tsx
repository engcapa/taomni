import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { approveDocument, chooseWorkspace, type DocumentDecision } from "../../../lib/orchestration/acpDocument";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { readAcpPeer, workspacePeer } from "../../../lib/orchestration/acpPeer";
import { publicTextFixture } from "../../../stubs/commands/orchestrationAcpDocument";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const file = (id: string) => screen.getByTestId("fleet-acp-file-" + id);
const button = () => screen.getByTestId("fleet-plan-approve");
const select = () => fireEvent.click(file("choose"));
const calls = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.approve" ? [args.request.params] : []);
const picker = "orchestration_acp_document";
const root = "/Users/qa/public";

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  vi.stubGlobal("crypto", webcrypto);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(project = root, options = "") {
  window.history.replaceState({}, "", "/?document=1&fleetFixture=acp-macos&workspace=1" + options);
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-agent");
  for (const [id, value] of [["objective", "Check a public example"], ["project", project], ["agent", "acp-v2"]]) {
    fireEvent.change(screen.getByTestId("fleet-new-run-" + id), { target: { value } });
  }
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("signed App Sandbox helper");
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("No credentials, network, tools or original file access");
  fireEvent.click(screen.getByTestId("fleet-new-run-submit"));
  await screen.findByTestId("fleet-acp-text-approval");
  const state = fleet.getState();
  const task = state.tasks.find((t) => t.planOnly && t.agentId === "acp-v2")!;
  const target = { generation: state.generation!, taskId: task.id, runId: task.runId, peerRef: state.acpV2Peer!.peerRef };
  return { task, target };
}

const ws = (id: string) => screen.getByTestId("fleet-acp-workspace-" + id);
const absent = () => screen.queryByTestId("fleet-acp-workspace");
const requests = () => invoke.mock.calls.flatMap(([cmd, args]) => cmd === picker ? [args.request] : []);
const choose = async () => { select(); return screen.findByTestId("fleet-acp-workspace"); };
const check = (id: string) => fireEvent.click(ws(id));

it("binds an isolated macOS workspace with distinct scope, peer identity and review receipts", async () => {
  const { target, task } = await open();
  const peer = fleet.getState().acpV2Peer!;
  expect(readAcpPeer(peer)).toEqual(peer);
  expect(peer.isolation).toBe("macos-wasi-workspace-v1");
  expect(workspacePeer(peer)).toBe(true);
  expect(workspacePeer({ ...peer, isolation: "macos-wasi-text-v1" })).toBe(false);
  expect(readAcpPeer({ ...peer, activeResume: true })).toBeNull();
  expect(readAcpPeer({ ...peer, isolation: "macos-wasi-workspace-v2" })).toBeNull();
  expect(readAcpPeer({ ...peer, root })).toBeNull();
  expect(ws("memory")).toHaveTextContent("read the numbered text once from memory");
  expect(ws("memory")).toHaveTextContent("Locking the Vault");
  expect(target.peerRef).toBe("8".repeat(64));
  const view = (await chooseWorkspace(target))!;
  const epoch = vault.getState().securityEpoch;
  const decision: DocumentDecision = {
    current: () => fleet.getState().selectedTaskId === task.id,
    ...target, review: view.review, confirmed: true, digest: view.digest, expiresAtMs: view.expiresAtMs,
    revision: task.revision, epoch, workspace: {
      reviewRef: view.reviewRef, entries: view.entries.map((e) => ({ ordinal: e.ordinal, digest: e.digest, confirmed: true })),
    },
  };
  for (const other of ["e", "9"]) {
    const oldTarget = { ...target, peerRef: other.repeat(64) };
    expect(approveDocument(decision, oldTarget, task.revision, epoch, true)).toBeNull();
    await expect(chooseWorkspace(oldTarget)).rejects.toThrow();
  }
  act(() => fleet.setState({ capabilities: ["run.plan", "acp.document"] }));
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  expect(await fleet.getState().approvePlan(task.runId, "approve", root, "main", ["worktree:read"], undefined, decision)).toBe(false);
  expect(calls()).toEqual([]);
});

it("requires all rows and a dedicated memory consent, then submits the pinned review without raw data", async () => {
  const { target } = await open();
  const panel = await choose();
  expect(requests()).toEqual([target]);
  expect(panel).toHaveTextContent("one in-memory copy");
  expect(ws("count")).toHaveTextContent("Reviewed 0 of 2 files · 73 bytes");
  expect(button()).toBeDisabled();
  check("row-2");
  expect(ws("confirm")).toBeDisabled();
  check("row-1");
  check("confirm");
  expect(button()).toBeEnabled();
  check("row-2");
  expect(ws("confirm")).not.toBeChecked();
  expect(button()).toBeDisabled();
  check("row-2");
  act(() => setLocale("zh-CN"));
  expect(ws("memory")).toHaveTextContent("按编号顺序读取一次文字");
  expect(panel).toHaveTextContent("内存副本");
  check("confirm");
  await act(async () => { fireEvent.click(button()); });
  expect(calls()).toHaveLength(1);
  expect(calls()[0]).toMatchObject({
    acpPeerRef: target.peerRef, approvedScope: ["worktree:read"],
    acpDocumentReview: { confirmed: true, entries: [{ ordinal: 1, confirmed: true }, { ordinal: 2, confirmed: true }] },
  });
  const wire = JSON.stringify(calls()[0].acpDocumentReview);
  for (const value of [root, "demo.rs", "public.txt", "fn greet", "你好", "descriptor"]) {
    expect(wire).not.toContain(value);
  }
  await waitFor(() => expect(absent()).toBeNull());
});

it("cancels a late native reply on a Vault transition and withdraws the original target", async () => {
  const { target } = await open();
  const result = publicTextFixture({ request: target }, { generation: target.generation });
  let send!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { send = resolve; }));
  select();
  expect(button()).toBeDisabled();
  act(() => vault.setState({ state: "locked", securityEpoch: 7 }));
  await act(async () => { send(result); });
  await waitFor(() => expect(requests().at(-1)).toEqual({ ...target, dismiss: expect.any(String) }));
  expect(absent()).toBeNull();
  expect(screen.queryByText(/Public sample for offline review/)).toBeNull();
  expect(calls()).toEqual([]);
});

it("drops a preview immediately on a change to the legacy macOS transport", async () => {
  const { target } = await open();
  await choose();
  check("row-1");
  const peer = fleet.getState().acpV2Peer!;
  act(() => fleet.setState({ acpV2Peer: { ...peer, isolation: "macos-wasi-text-v1", peerRef: "e".repeat(64) } }));
  expect(absent()).toBeNull();
  expect(screen.queryByTestId("fleet-acp-workspace-memory")).toBeNull();
  expect(calls()).toEqual([]);
  await waitFor(() => expect(requests().at(-1)).toEqual({ ...target, dismiss: expect.any(String) }));
});
