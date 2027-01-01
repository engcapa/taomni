import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { approveDocument, chooseWorkspace, acknowledgedDocument, type WorkspacePreview, type DocumentDecision } from "../../../lib/orchestration/acpDocument";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { readAcpPeer } from "../../../lib/orchestration/acpPeer";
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
const root = "C:\\QA\\public";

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

async function open(project = root, options = "", linux = false) {
  const fixture = linux ? "acp-linux-workspace" : "acp-text";
  window.history.replaceState({}, "", `/?document=1&fleetFixture=${fixture}&workspace=1` + options);
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-agent");
  for (const [id, value] of [["objective", "Check a public example"], ["project", project], ["agent", "acp-v2"]]) {
    fireEvent.change(screen.getByTestId("fleet-new-run-" + id), { target: { value } });
  }
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent(linux ? "numbered text you approve" : "one temporary copy");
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

it("binds a distinct Windows mode and accepts neither active replay nor incompatible approvals", async () => {
  const { target, task } = await open();
  const peer = fleet.getState().acpV2Peer!;
  expect(peer.isolation).toBe("windows-lpac-workspace-v1");
  expect(readAcpPeer(peer)).toEqual(peer);
  expect(readAcpPeer({ ...peer, activeResume: true })).toBeNull();
  expect(readAcpPeer({ ...peer, isolation: "windows-lpac-workspace-v2" })).toBeNull();
  expect(readAcpPeer({ ...peer, root })).toBeNull();
  const view = (await chooseWorkspace(target))!;
  const epoch = vault.getState().securityEpoch;
  const decision: DocumentDecision = {
    current: () => fleet.getState().selectedTaskId === task.id,
    ...target, review: view.review, confirmed: true, digest: view.digest, expiresAtMs: view.expiresAtMs,
    revision: task.revision, epoch, workspace: {
      reviewRef: view.reviewRef, entries: view.entries.map((e) => ({ ordinal: e.ordinal, digest: e.digest, confirmed: true })),
    },
  };
  expect(approveDocument(decision, target, task.revision, epoch)).toBeNull();
  expect(approveDocument({ ...decision, workspace: undefined }, target, task.revision, epoch, true)).toBeNull();
  expect(approveDocument(decision, target, task.revision, epoch, true)).toMatchObject({ entries: decision.workspace!.entries });
  const receipt = { acpDocumentReviewed: true, acpWorkspaceReviewed: { files: 2, reviewRef: view.reviewRef } };
  expect(acknowledgedDocument(receipt, decision)).toBe(true);
  for (const patch of [{ files: 1 }, { reviewRef: "0".repeat(64) }, { extra: "secret" }]) {
    expect(acknowledgedDocument({ ...receipt, acpWorkspaceReviewed: { ...receipt.acpWorkspaceReviewed, ...patch } }, decision)).toBe(false);
  }
  act(() => fleet.setState({ capabilities: ["run.plan", "acp.document"] }));
  expect(await fleet.getState().approvePlan(task.runId, "approve", root, "main", ["worktree:read"], undefined, decision)).toBe(false);
  expect(calls()).toEqual([]);
});

it("requires a decision per file and a separate temporary-copy confirmation without sending paths or texts", async () => {
  const { target } = await open();
  expect(button()).toBeEnabled();
  expect(file("location")).toHaveTextContent("folder on its path is replaced");
  file("choose").focus();
  const panel = await choose();
  expect(requests()).toEqual([target]);
  expect(panel).toHaveTextContent("examples/public.txt");
  expect(panel).toHaveTextContent("examples/demo.rs");
  expect(ws("count")).toHaveTextContent("Reviewed 0 of 2 files · 73 bytes");
  await waitFor(() => expect(screen.getByLabelText("Contents of file #1")).toHaveFocus());
  expect(screen.getByLabelText("Contents of file #2").textContent).toBe("fn greet() {}\n");
  expect(ws("confirm")).toBeDisabled();
  expect(button()).toBeDisabled();
  check("row-2");
  expect(ws("count")).toHaveTextContent("Reviewed 1 of 2 files");
  expect(ws("confirm")).toBeDisabled();
  check("row-1");
  check("confirm");
  expect(button()).toBeEnabled();
  check("row-1");
  expect(ws("confirm")).not.toBeChecked();
  expect(button()).toBeDisabled();
  check("row-1");
  check("confirm");
  expect(calls()).toEqual([]);
  await act(async () => { fireEvent.click(button()); });
  expect(calls()).toHaveLength(1);
  const approval = calls()[0];
  expect(approval.acpPeerRef).toBe(target.peerRef);
  expect(approval.approvedScope).toEqual(["worktree:read"]);
  expect(approval.acpDocumentReview).toEqual({
    confirmed: true, review: expect.stringMatching(/^[a-z0-9-]{36}$/),
    digest: "5d274ff0423ea0071f2a6d553f5ca39cb2b0665d36decfca1c85e17b6a3283d7",
    entries: [
      { ordinal: 1, confirmed: true, digest: "209ec296c6b2b3640ac5443ad8570935ec7d6415c12240d92c5b1da0d13cde87" },
      { ordinal: 2, confirmed: true, digest: "4277a9e22b2137428f95f8b17744faab0a98b023c8f52a7f37fe8094f4a7835e" },
    ],
  });
  for (const hidden of ["demo.rs", "public.txt", "fn greet", "你好", "reviewRef"]) {
    expect(JSON.stringify(approval.acpDocumentReview)).not.toContain(hidden);
  }
  await waitFor(() => expect(absent()).toBeNull());
});

it("does not display a partial set and supports a fresh selection, withdrawal and explicit text-only fallback", async () => {
  const { target } = await open(root, "&invalidPreview=first");
  select();
  expect(await screen.findByTestId("fleet-acp-file-error")).toHaveTextContent("could not be verified together");
  expect(screen.queryByText(/malformed must stay hidden/)).toBeNull();
  expect(absent()).toBeNull();
  expect(button()).toBeDisabled();
  await choose();
  check("row-2");
  act(() => setLocale("zh-CN"));
  expect(file("location")).toHaveTextContent("重新选择文件并核对正文");
  expect(ws("count")).toHaveTextContent("已复核 1 / 2 个文件");
  expect(file("remove")).toHaveTextContent("移除所选文件");
  file("remove").focus();
  await act(async () => { fireEvent.click(file("remove")); });
  expect(requests().at(-1)).toEqual({ ...target, dismiss: expect.stringMatching(/^[0-9a-f-]{36}$/) });
  expect(absent()).toBeNull();
  await waitFor(() => expect(file("choose")).toHaveFocus());
  expect(button()).toBeEnabled();
  expect(calls()).toEqual([]);
  await act(async () => { fireEvent.click(button()); });
  expect(calls()[0].acpDocumentReview).toBeUndefined();
});

it("keeps plain task approval available after native picker cancellation and denies project labels", async () => {
  await open(root, "&cancelPicker=1");
  await act(async () => { select(); });
  expect(absent()).toBeNull();
  expect(button()).toBeEnabled();
  expect(calls()).toEqual([]);
  cleanup();
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  await open("plain-name");
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
});

it("withdraws an obsolete native dialog result after a Vault transition", async () => {
  const { target } = await open();
  const view = publicTextFixture({ request: target }, fleet.getState() as { generation: string });
  let resolve!: (receipt: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  select();
  expect(button()).toBeDisabled();
  act(() => vault.setState({ state: "locked", securityEpoch: 7 }));
  await act(async () => { resolve(view); });
  await waitFor(() => expect(requests().some((r) => r.dismiss)).toBe(true));
  expect(absent()).toBeNull();
  expect(screen.queryByText(/Public sample for offline review/)).toBeNull();
  expect(calls()).toEqual([]);
});

it("keeps the old selection invalid after expiry or a changed owner", async () => {
  await open();
  await choose();
  check("row-1");
  check("row-2");
  check("confirm");
  vi.useFakeTimers();
  vi.setSystemTime(Date.now() + 121_000);
  act(() => setLocale("zh-CN"));
  expect(file("error")).toHaveTextContent("已变更或过期");
  expect(absent()).toBeNull();
  expect(button()).toBeDisabled();
  vi.useRealTimers();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  expect(calls()).toEqual([]);
});

it("rejects a legacy inline approval receipt for a reviewed workspace", async () => {
  const { task } = await open();
  await choose();
  check("row-1");
  check("row-2");
  check("confirm");
  invoke.mockResolvedValueOnce({ ok: true, result: { runId: task.runId, decision: "approve", affectedTasks: 1,
    acpDocumentReviewed: true } });
  fireEvent.click(button());
  await waitFor(() => expect(fleet.getState().error).toBe("orch.error.acpUnsynchronized"));
  expect(absent()).toBeNull();
  expect(button()).toBeDisabled();
});

it("recomputes each UTF-8 digest and its ordered file commitment before showing any source", async () => {
  const { target } = await open();
  const base = publicTextFixture({ request: target }, { generation: target.generation }) as Omit<WorkspacePreview, "reviewRef">;
  const [a, b] = base.entries;
  for (const patch of [
    { entries: [a] }, { entries: [b, a] }, { entries: [a, { ...b, ordinal: 1 }] },
    { entries: [a, { ...b, digest: a.digest }] }, { entries: [a, { ...b, relative: a.relative.toUpperCase() }] },
    { entries: [a, { ...b, relative: "../old.rs" }] }, { entries: [a, { ...b, text: "invalid text!" }] },
    { entries: [a, { ...b, text: "x".repeat(16385) }] }, { entries: [a, { ...b, bytes: b.bytes + 1 }] },
    { entries: [a, { ...b, rawPath: root }] }, { entries: Array.from({ length: 9 }, () => a) },
    { digest: a.digest }, { bytes: 72 }, { generation: "old" }, { taskId: "new" }, { expiresAtMs: 1 },
    { peerRef: "d".repeat(64) }, { nativePath: root },
  ]) {
    invoke.mockResolvedValueOnce({ ...base, ...patch });
    await expect(chooseWorkspace(target)).rejects.toThrow();
  }
  expect(absent()).toBeNull();
});

it("requires explicit Linux inline delivery and a fresh confirmation for each numbered public text", async () => {
  const { target } = await open("/work/approved", "", true);
  const peer = fleet.getState().acpV2Peer!;
  expect(peer.inlineWorkspace).toBe(true);
  expect(peer.isolation).toBe("linux-bwrap-workspace-v1");
  expect(readAcpPeer(peer)).toEqual(peer);
  const { inlineWorkspace: _, ...legacy } = peer;
  expect(readAcpPeer(legacy)).toBeNull();
  expect(readAcpPeer({ ...peer, inlineWorkspace: false })).toBeNull();
  expect(readAcpPeer({ ...peer, activeResume: true })).toBeNull();
  expect(readAcpPeer({ ...peer, isolation: "linux-bwrap-text-v1" })).toBeNull();
  expect(target.peerRef).toBe("4".repeat(64));
  expect(ws("inline")).toHaveTextContent("without paths or original names");
  expect(screen.getByTestId("fleet-acp-linux-boundary")).toHaveTextContent(target.peerRef);
  expect(screen.queryByTestId("fleet-acp-workspace-memory")).toBeNull();
  await choose();
  check("row-1");
  expect(ws("confirm")).toBeDisabled();
  check("row-2");
  check("confirm");
  expect(button()).toBeEnabled();
  check("row-2");
  expect(button()).toBeDisabled();
  expect(ws("confirm")).not.toBeChecked();
  check("row-2");
  check("confirm");
  act(() => setLocale("zh-CN"));
  expect(ws("inline")).toHaveTextContent("不含路径或原文件名");
  await act(async () => { fireEvent.click(button()); });
  expect(calls()).toHaveLength(1);
  const decision = calls()[0];
  expect(decision.acpPeerRef).toBe(target.peerRef);
  expect(decision.acpDocumentReview.entries).toHaveLength(2);
  expect(decision.approvedScope).toEqual(["worktree:read"]);
  for (const hidden of ["public.txt", "demo.rs", "fn greet", "你好", "relative", "text"]) {
    expect(JSON.stringify(decision.acpDocumentReview)).not.toContain(hidden);
  }
  await waitFor(() => expect(absent()).toBeNull());
});

it.each(["acp.linuxWorkspace", "acp.workspaceSnapshot", "acp.document"])("losing %s clears the Linux text and forbids approval", async (cap) => {
  const { task } = await open("/work/approved", "", true);
  await choose();
  check("row-1");
  check("row-2");
  check("confirm");
  expect(button()).toBeEnabled();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== cap) }));
  expect(absent()).toBeNull();
  expect(button()).toBeDisabled();
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  expect(await fleet.getState().approvePlan(task.runId, "approve", "/work/approved", "main", ["worktree:read"])).toBe(false);
  expect(calls()).toEqual([]);
});
