import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const item = (name: string) => screen.getByTestId("fleet-handoff-" + name);
const missing = (name: string) => expect(screen.queryByTestId("fleet-handoff-" + name)).toBeNull();
const press = (name: string) => act(async () => { fireEvent.click(item(name)); });
const pick = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const requests = (kind: string) => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" &&
  args.request.command === "handoff." + kind ? [args.request.params] : []);
const source = () => fleet.getState().tasks.find((row) => row.id === "T-145")!;

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
});

async function open(gemini = false) {
  window.history.replaceState({}, "", "/?fleetFixture=portable-handoff" + (gemini ? "&portableSource=gemini" : ""));
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-145"));
  await press("open");
  pick("target", "T-147");
  pick("purpose", "review");
  invoke.mockClear();
}

function change(id: string, patch: Partial<OrchestrationTask>) {
  fleet.setState((s) => ({ tasks: s.tasks.map((t) => t.id === id ? { ...t, ...patch } : t) }));
}

async function review() {
  await open();
  await press("portable");
  pick("budget", "1000");
  await press("summary");
  await press("recent");
  await press("review");
  return item("preview");
}

it("offers the optional route only for review, with its own choices and a fresh conservative budget", async () => {
  await open();
  expect(item("target")).toHaveTextContent("Verify checkout changes");
  expect(item("target")).not.toHaveTextContent("T-147");
  expect(item("portable")).not.toBeChecked();
  pick("purpose", "diagnose");
  missing("portable");
  pick("purpose", "review");
  await press("field-taskState");
  await press("portable");
  missing("field-taskState");
  expect(item("summary")).not.toBeChecked();
  expect(item("recent")).not.toBeChecked();
  expect(item("budget")).toHaveValue(16000);
  expect(item("card")).toHaveTextContent("one byte per token");
  for (const value of ["", "999", "64001", "1000.1", "1e4"]) {
    pick("budget", value);
    expect(item("budget")).toHaveAttribute("aria-invalid", "true");
    expect(item("review")).toBeDisabled();
  }
  pick("budget", "64001");
  fireEvent.blur(item("budget"));
  expect(item("budget")).toHaveValue(64000);
  expect(requests("prepare")).toHaveLength(0);
  await press("summary");
  await press("portable");
  expect(item("field-taskState")).not.toBeChecked();
  expect(item("review")).toBeDisabled();
  await press("portable");
  expect(item("summary")).not.toBeChecked();
  expect(item("budget")).toHaveValue(16000);
  pick("target", "");
  missing("budget");
  expect(item("review")).toBeDisabled();
});

it("uses the original active Codex edge with Gemini and no optional content by default", async () => {
  await open(true);
  await press("portable");
  await press("review");
  expect(requests("prepare")).toEqual([{
    runId: "run-checkout-2", sourceTaskId: "T-145", sourceRevision: "1",
    targetThread: "T-147", targetRevision: "1", targetDispatch: "disp-147", purpose: "review",
    fields: [], portable: { budgetTokens: 16000, includeSummary: false, includeRecent: false },
  }]);
  expect(item("preview")).toHaveFocus();
  expect(item("preview")).toHaveTextContent("Read-only plan approved");
  expect(item("preview")).not.toHaveTextContent(/artifact|recent|reviewSent|Example private/i);
  missing("portable-counts");
  expect(requests("confirm")).toHaveLength(0);
  fireEvent.keyDown(item("preview"), { key: "Escape", keyCode: 229 });
  expect(requests("confirm")).toHaveLength(0);
  await act(async () => { fireEvent.keyDown(item("preview"), { key: "Escape" }); });
  expect(requests("confirm")).toHaveLength(1);
  expect(requests("confirm")[0].deliveryMode).toBe("revoke");
  expect(item("notice")).toHaveTextContent("withdrawn");
  expect(item("notice")).toHaveFocus();
  expect(item("review")).toBeDisabled();
  expect(item("portable")).not.toBeChecked();
  missing("confirmed");
});

it("separates newest counts, budget omissions and earlier batches, with only a local pending receipt", async () => {
  const preview = await review();
  expect(preview).toHaveFocus();
  expect(preview).toHaveTextContent("Verify checkout changes");
  expect(preview).toHaveTextContent("Worktree changes approved");
  expect(preview).toHaveTextContent("Artifact preservation recorded");
  expect(preview).toHaveTextContent("of 1000 bytes");
  expect(item("portable-counts")).toHaveTextContent("7 earlier");
  expect(item("portable-counts")).toHaveTextContent("4 included, 28 omitted");
  expect(preview).toHaveTextContent("918 of 1000 bytes");
  expect(preview).not.toHaveTextContent(/T-14|disp-|reviewSent|artifactPreserved|ho-|task\/|planChangeApproved|Example private/);
  act(() => setLocale("zh-CN"));
  expect(preview).toHaveTextContent("仅投递到本机");
  expect(item("portable-counts")).toHaveTextContent("更早 7 批");
  expect(preview).toHaveFocus();
  await act(async () => { await fleet.getState().refresh(); });
  expect(item("preview")).toHaveFocus();
  const original = source().handoff!;
  expect(original.omittedCount).toBeGreaterThan(0);
  expect(original.fields.slice(0, 4)).toEqual(["task", "decision", "summary", "recent1"]);
  await press("approve");
  expect(requests("confirm")).toEqual([{
    handoffId: original.handoffId, previewHash: expect.stringMatching(/^[a-f0-9]{64}$/),
    targetThread: "T-147", runId: "run-checkout-2", deliveryMode: "native",
  }]);
  expect(item("confirmed")).toHaveTextContent("Verify checkout changes");
  expect(item("confirmed")).not.toHaveTextContent(/T-14|disp-|del-|ho-/);
  missing("injected");
  await press("status");
  expect(requests("confirm")).toHaveLength(1);
  expect(requests("ack")).toHaveLength(0);
  expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_database_session")).toBe(false);
});

it.each([
  { slotHeld: false }, { dispatchState: "fenced" }, { activeDispatchId: "replacement" },
  { dependsOn: ["T-146"] }, { requestedScope: ["worktree:read"] }, { title: "Different task" },
])("retires a preview across a transient target change %j", async (patch) => {
  await review();
  const button = item("approve");
  const original = fleet.getState().tasks.find((task) => task.id === "T-147")!;
  act(() => { change("T-147", patch); change("T-147", original); });
  missing("preview");
  expect(item("target")).toHaveValue("");
  fireEvent.click(button);
  expect(requests("confirm")).toHaveLength(0);
});

it("clears the preview and private choices even after a same-batch Vault relock", async () => {
  await review();
  act(() => { vault.setState({ state: "locked" }); vault.setState({ state: "unlocked" }); });
  missing("preview");
  missing("budget");
  expect(requests("confirm")).toHaveLength(0);
});

it.each(["order", "omitted", "missing", "legacy"])("rejects a different pending and injected witness on %s", async (which) => {
  await review();
  await press("approve");
  const original = source().handoff!;
  const altered = {
    ...original,
    ...(which === "order" && { fields: [...original.fields].reverse() }),
    ...(which === "omitted" && { omittedCount: original.omittedCount! - 1 }),
    ...(which === "missing" && { omittedCount: undefined }),
    ...(which === "legacy" && { fields: ["taskState"], omittedCount: 0 }),
  };
  act(() => change("T-145", { handoff: altered }));
  missing("confirmed");
  missing("injected");
  expect(item("notice")).toHaveTextContent("Outcome unknown");
  act(() => change("T-145", { handoff: { ...altered, deliveryState: "injected" } }));
  missing("injected");
  await press("recheck");
  expect(item("confirmed")).toBeVisible();
  act(() => change("T-145", { handoff: { ...original, deliveryState: "injected" } }));
  await waitFor(() => expect(item("injected")).toHaveTextContent("Verify checkout changes"));
  expect(item("injected")).not.toHaveTextContent(/T-14|del-|ho-/);
  expect(requests("confirm")).toHaveLength(1);
});

it("returns to a separate 256-byte ordinary review after switching off the portable route", async () => {
  await open();
  await press("portable");
  await press("summary");
  await press("portable");
  await press("field-operation");
  await press("review");
  expect(item("preview")).toHaveTextContent("of 256 bytes");
  expect(item("preview")).toHaveTextContent("workspaceChange");
  expect(requests("prepare")[0].fields).toEqual(["operation"]);
  expect(requests("prepare")[0]).not.toHaveProperty("portable");
  missing("portable-counts");
});

it("previews by Enter after composition and retires the review if the exact snapshot witness changes", async () => {
  await open();
  await press("portable");
  fireEvent.keyDown(item("budget"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(item("budget"), { key: "Enter", keyCode: 229 });
  expect(requests("prepare")).toHaveLength(0);
  await act(async () => { fireEvent.keyDown(item("budget"), { key: "Enter" }); });
  expect(item("preview")).toHaveFocus();
  await act(async () => { await fleet.getState().refresh(); });
  const witness = source().handoff!;
  expect(witness.fields).toEqual(["task", "decision"]);
  act(() => change("T-145", { handoff: { ...witness, omittedCount: 1 } }));
  missing("preview");
  missing("approve");
  expect(requests("confirm")).toHaveLength(0);
});

it("does not turn a replaced or malformed prepared body into a confirmation", async () => {
  await open();
  await press("portable");
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration<Record<string, unknown>>(cmd, args);
    if (cmd === "orchestration_request" && args.request.command === "handoff.prepare") {
      Object.assign(result.result as object, { sourceRead: { operationId: "never disclose" } });
    }
    return result;
  });
  await press("review");
  expect(item("notice")).toHaveTextContent("Could not verify");
  expect(item("card")).not.toHaveTextContent("never disclose");
  missing("approve");
  missing("preview");
  expect(requests("confirm")).toHaveLength(0);
});
