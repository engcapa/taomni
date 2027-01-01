import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { approveDocument, chooseDocument, type DocumentPreview } from "../../../lib/orchestration/acpDocument";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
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

async function open(project = root, mac: boolean | "linux" = false) {
  window.history.replaceState({}, "", "/?document=1&fleetFixture=" + (mac === "linux" ? "acp-linux" : mac ? "acp-macos" : "acp-text"));
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-agent");
  for (const [id, value] of [["objective", "Check a public example"], ["project", project], ["agent", "acp-v2"]]) {
    fireEvent.change(screen.getByTestId("fleet-new-run-" + id), { target: { value } });
  }
  fireEvent.click(screen.getByTestId("fleet-new-run-submit"));
  await screen.findByTestId("fleet-acp-text-approval");
  const state = fleet.getState();
  const task = state.tasks.find((t) => t.planOnly && t.agentId === "acp-v2")!;
  const target = { generation: state.generation!, taskId: task.id, runId: task.runId, peerRef: state.acpV2Peer!.peerRef };
  return { task, target };
}

it.each([false, "linux"] as const)("shows a literal UTF-8 preview and sends only a confirmed ticket on %s", async (mode) => {
  const { task, target } = await open(root, mode);
  expect(target.peerRef).toBe((mode === "linux" ? "3" : "d").repeat(64));
  expect(button()).toBeEnabled();
  select();
  expect(button()).toBeDisabled();
  await screen.findByTestId("fleet-acp-file-confirm");
  expect(invoke.mock.calls.filter(([name]) => name === picker)).toEqual([[picker, { request: target }]]);
  expect(file("summary")).toHaveTextContent("examples/public.txt");
  expect(file("summary")).toHaveTextContent("59 bytes");
  expect(file("preview").textContent).toBe("Public sample for offline review.\n你好，示例文本。\n");
  expect(file("confirm")).not.toBeChecked();
  expect(button()).toBeDisabled();
  fireEvent.click(button());
  expect(calls()).toEqual([]);
  fireEvent.click(file("confirm"));
  expect(button()).toBeEnabled();
  await act(async () => { fireEvent.click(file("remove")); });
  expect(invoke.mock.calls.filter(([name]) => name === picker).at(-1)).toEqual([
    picker, { request: { ...target, dismiss: expect.stringMatching(/^[0-9a-f-]{36}$/) } },
  ]);
  expect(screen.queryByTestId("fleet-acp-file-preview")).toBeNull();
  expect(button()).toBeEnabled();
  select();
  await screen.findByTestId("fleet-acp-file-confirm");
  expect(button()).toBeDisabled();
  fireEvent.click(file("confirm"));
  await act(async () => { fireEvent.click(button()); });
  expect(calls()).toEqual([{
    runId: task.runId, decision: "approve", expectedBaseRef: "main", expectedProjectId: root,
    approvedScope: ["worktree:read"], acpPeerRef: target.peerRef,
    acpDocumentReview: { confirmed: true, review: expect.stringMatching(/^[0-9a-f-]{36}$/),
      digest: "209ec296c6b2b3640ac5443ad8570935ec7d6415c12240d92c5b1da0d13cde87" },
  }]);
  expect(screen.queryByTestId("fleet-acp-file-preview")).toBeNull();
});

it("ignores an old native dialog result and keeps an expired selection blocked across Vault transitions", async () => {
  const { target } = await open("/tmp/sample", true);
  const receipt = await invokeOrchestration<DocumentPreview>(picker, { request: target });
  let finish!: (value: DocumentPreview) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  select();
  expect(file("choose")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-cancel")).toBeDisabled();
  act(() => vault.setState({ securityEpoch: 4, transitionPending: true }));
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  expect(button()).toBeDisabled();
  act(() => vault.setState({ securityEpoch: 5, transitionPending: false }));
  await act(async () => { finish(receipt); });
  expect(file("error")).toHaveTextContent("expired or changed");
  expect(screen.queryByTestId("fleet-acp-file-preview")).toBeNull();
  expect(button()).toBeDisabled();
  select();
  fireEvent.click(await screen.findByTestId("fleet-acp-file-confirm"));
  expect(button()).toBeEnabled();
  act(() => vault.setState({ securityEpoch: 6, state: "locked" }));
  expect(screen.queryByText(/public sample/i)).toBeNull();
  expect(button()).toBeDisabled();
  expect(calls()).toEqual([]);
});

it("rejects an altered digest or stale target before displaying content and requires deliberate removal", async () => {
  const { target } = await open();
  const receipt = await invokeOrchestration<DocumentPreview>(picker, { request: target });
  invoke.mockResolvedValueOnce({ ...receipt, text: receipt.text.replace("Public", "Hidden") });
  select();
  expect(await screen.findByTestId("fleet-acp-file-error")).toHaveTextContent("could not be verified");
  expect(screen.queryByText(/Hidden sample/)).toBeNull();
  expect(button()).toBeDisabled();
  fireEvent.click(file("remove"));
  expect(button()).toBeEnabled();
  invoke.mockResolvedValueOnce(null);
  await act(async () => { select(); });
  expect(button()).toBeEnabled();
  expect(screen.queryByTestId("fleet-acp-file-remove")).toBeNull();
  for (const patch of [{ extra: true }, { review: "fake" }, { relative: "../source.md" },
    { relative: "C:\\private.txt" }, { relative: ".git/notes.txt" }, { generation: "stale" },
    { taskId: "other" }, { runId: "other" }, { peerRef: "b".repeat(64) }, { bytes: 1 },
    { text: "bad\u202e" }, { issuedAtMs: 1, expiresAtMs: 120001 }, { expiresAtMs: receipt.expiresAtMs + 1 }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(chooseDocument(target)).rejects.toThrow();
  }
  expect(calls()).toEqual([]);
});

it("clears the displayed body when a plan changes and refuses stale or cross-owner store approvals", async () => {
  const { target, task } = await open();
  const receipt = await invokeOrchestration<DocumentPreview>(picker, { request: target });
  const epoch = vault.getState().securityEpoch;
  const review = { ...target, current: () => fleet.getState().selectedTaskId === task.id,
    epoch, revision: task.revision, confirmed: true as const,
    digest: receipt.digest, review: receipt.review, expiresAtMs: receipt.expiresAtMs };
  for (const patch of [{ epoch: epoch + 1 }, { revision: "other" }, { taskId: "other" }, { runId: "other" },
    { peerRef: "e".repeat(64) }, { digest: "invalid" }, { expiresAtMs: 1 }, { confirmed: false as true }]) {
    expect(approveDocument({ ...review, ...patch }, target, task.revision, epoch)).toBeNull();
  }
  select();
  fireEvent.click(await screen.findByTestId("fleet-acp-file-confirm"));
  const approve = () => fleet.getState().approvePlan(task.runId, "approve", root, "main", ["worktree:read"], undefined, review);
  act(() => fleet.setState({ tasks: [{ ...task, revision: "10" }] }));
  expect(screen.queryByText(/public sample/i)).toBeNull();
  expect(button()).toBeDisabled();
  expect(await approve()).toBe(false);
  act(() => fleet.setState({ tasks: [task], windowLabel: "other" }));
  expect(await approve()).toBe(false);
  act(() => fleet.setState({ windowLabel: "main", capabilities: ["run.plan"] }));
  expect(await approve()).toBe(false);
  expect(calls()).toEqual([]);
});

it("cannot count an older approval response as an acknowledged document", async () => {
  const { task } = await open();
  select();
  fireEvent.click(await screen.findByTestId("fleet-acp-file-confirm"));
  invoke.mockResolvedValueOnce({ ok: true, result: { runId: task.runId, decision: "approve", affectedTasks: 1 } });
  fireEvent.click(button());
  await waitFor(() => expect(fleet.getState().error).toBe("orch.error.acpUnsynchronized"));
  expect(button()).toBeDisabled();
  expect(screen.queryByText(/public sample/i)).toBeNull();
});

it("does not offer the picker for a project label", async () => {
  await open("example");
  expect(screen.queryByTestId("fleet-acp-file-choose")).toBeNull();
  expect(button()).toBeEnabled();
});

it("expires an approved preview, clears the text and restores focus after explicit removal", async () => {
  await open();
  file("choose").focus();
  select();
  await screen.findByTestId("fleet-acp-file-confirm");
  await waitFor(() => expect(file("preview")).toHaveFocus());
  fireEvent.click(file("confirm"));
  expect(button()).toBeEnabled();
  vi.useFakeTimers();
  vi.setSystemTime(Date.now() + 121_000);
  act(() => setLocale("zh-CN"));
  expect(file("error")).toHaveTextContent("复核已过期");
  expect(screen.queryByTestId("fleet-acp-file-preview")).toBeNull();
  expect(button()).toBeDisabled();
  vi.useRealTimers();
  file("remove").focus();
  fireEvent.click(file("remove"));
  await waitFor(() => expect(file("choose")).toHaveFocus());
  expect(button()).toBeEnabled();
  expect(calls()).toEqual([]);
});

it("does not steal focus from a different control when the selection finishes asynchronously", async () => {
  const { target } = await open();
  const receipt = await invokeOrchestration<DocumentPreview>(picker, { request: target });
  let complete!: (value: DocumentPreview) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  file("choose").focus();
  select();
  const other = screen.getByTestId("fleet-task-item-T-141");
  other.focus();
  expect(other).toHaveFocus();
  await act(async () => { complete(receipt); });
  await screen.findByTestId("fleet-acp-file-confirm");
  await act(async () => { await new Promise((resolve) => requestAnimationFrame(resolve)); });
  expect(other).toHaveFocus();
});

it("requires a fresh file review after opening and leaving a different run", async () => {
  const { target } = await open();
  select();
  fireEvent.click(await screen.findByTestId("fleet-acp-file-confirm"));
  expect(button()).toBeEnabled();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  const objective = await screen.findByTestId("fleet-new-run-objective");
  expect(screen.queryByTestId("fleet-acp-file-preview")).toBeNull();
  fireEvent.keyDown(objective, { key: "Escape" });
  await waitFor(() => expect(screen.queryByTestId("fleet-new-run-modal")).toBeNull());
  expect(screen.queryByTestId("fleet-acp-file-confirm")).toBeNull();
  expect(file("error")).toHaveTextContent("expired or changed");
  expect(button()).toBeDisabled();
  expect(calls()).toEqual([]);
  expect(invoke.mock.calls.filter(([name]) => name === picker)).toEqual([
    [picker, { request: target }],
    [picker, { request: { ...target, dismiss: expect.stringMatching(/^[0-9a-f-]{36}$/) } }],
  ]);
  select();
  const confirm = await screen.findByTestId("fleet-acp-file-confirm");
  expect(confirm).not.toBeChecked();
  expect(button()).toBeDisabled();
  fireEvent.click(confirm);
  expect(button()).toBeEnabled();
});
