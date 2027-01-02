import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot as Snapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const race = (name: string) => screen.getByTestId("fleet-race-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-race-" + name)).toBeNull();
const fill = (name: string, value: string) => fireEvent.change(race(name), { target: { value } });
const dialog = () => screen.queryByTestId("confirm-dialog-message");
const send = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const submissions = () => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request"
  && args?.request?.command === "race.create" ? [args.request] : []);
const reads = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe").length;
const models = ["codex:gpt-5-codex", "claude-code:claude-sonnet-4-5", "acp:gemini-2.5-pro"];

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=race-start");
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-run-tools", {}, { timeout: 15000 }));
  await screen.findByTestId("fleet-tools-modal");
}

async function review() {
  fill("models", models.join("\n"));
  fill("limit", "0.100000001");
  race("create").focus();
  fireEvent.click(race("create"));
  await screen.findByTestId("confirm-dialog-message");
}

it("never borrows another budget and confirms two trimmed model IDs with an exact combined limit", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  await open();
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "9" } });
  fill("models", "  codex:gpt-5-codex \n\nclaude-code:claude-sonnet-4-5  ");
  expect(race("create")).toBeDisabled();
  expect(race("limit")).toHaveValue("");
  fill("limit", "0.000000001");
  expect(race("total")).toHaveTextContent("$0.000000002");
  race("create").focus();
  fireEvent.click(race("create"));
  const prompt = await screen.findByTestId("confirm-dialog-message");
  expect(prompt).toHaveTextContent("run-billing-1");
  expect(prompt).toHaveTextContent("T-141");
  expect(prompt).toHaveTextContent(models[0]);
  expect(prompt).toHaveTextContent(models[1]);
  expect(prompt).toHaveTextContent("$0.000000001");
  expect(prompt).toHaveTextContent("$0.000000002");
  expect(prompt).toHaveTextContent("write access");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(submissions()).toEqual([]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(race("create")).toHaveFocus());
  expect(submissions()).toEqual([]);
  fireEvent.click(race("create"));
  await screen.findByTestId("confirm-dialog-message");
  send();
  expect(await screen.findByTestId("fleet-race-error")).toHaveTextContent("orch.error.previewOnly");
  expect(submissions()).toHaveLength(1);
  absent("registered");
});

it("withdraws creation from a ready writable source without the explicit capability", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  await open();
  act(() => fleet.setState({ capabilities: ["run.tools"] }));
  absent("create");
  absent("models");
  absent("limit");
  expect(submissions()).toEqual([]);
});

it("does not accept empty, repeated, overlong, control-filled or four model requests", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  await open();
  fill("limit", "0.5");
  for (const text of ["", "codex", "Codex\ncodex", "a\nb\nc\nd", "codex:x\nclaude:" + "模".repeat(65), "codex:x\nclaude:abc\tdef"]) {
    fill("models", text);
    expect(race("create")).toBeDisabled();
  }
  fill("models", models.join("\n"));
  expect(race("create")).toBeEnabled();
  for (const amount of ["0", "-1", " 9", ".7", "1.0000000001", "9e1", "NaN"]) {
    fill("limit", amount);
    expect(race("create")).toBeDisabled();
  }
  expect(submissions()).toEqual([]);
});

it.each(["reply", "event"])("checks a single registration after the %s arrives first", async (first) => {
  if (first === "event") invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (args?.request?.command === "race.create") await fleet.getState().refresh();
    return reply;
  });
  await open();
  const before = reads();
  await review();
  expect(dialog()).toHaveTextContent("$0.100000001");
  expect(dialog()).toHaveTextContent("$0.300000003");
  for (const model of models) expect(dialog()).toHaveTextContent(model);
  expect(submissions()).toEqual([]);
  expect(screen.getByTestId("fleet-tools-close")).toBeDisabled();
  send();
  const notice = await screen.findByTestId("fleet-race-registered", {}, { timeout: 8000 });
  expect(notice).toHaveTextContent("3 tasks registered");
  expect(notice).not.toHaveTextContent("/qa/projects/race-start");
  expect(notice).toHaveFocus();
  expect(reads()).toBe(before + 1);
  expect(submissions()).toHaveLength(1);
  expect(submissions()[0].requestId).toMatch(/^race-create-/);
  expect(submissions()[0].params).toEqual({
    runId: "run-billing-1", sourceTaskId: "T-141", sourceRevision: "1", generation: "browser-stub-gen-1",
    repoRoot: "/qa/projects/race-start", baseRef: "main", objective: "Fix payment callback idempotency",
    humanConfirmed: true, models, perModelBudgetNano: "100000001",
  });
  expect(race("models")).toHaveValue("");
  expect(race("limit")).toHaveValue("");
  expect(race("create")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent("已登记 3 项任务");
  act(() => {
    const old = vault.getState();
    vault.setState({ transitionPending: true });
    vault.setState(old, true);
  });
  absent("registered");
});

it("ignores a conflicting receipt, withholds paths and refreshes without resubmission", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=race-start&raceStartReceipt=conflict");
  await open();
  await review();
  send();
  const message = await screen.findByTestId("fleet-race-error");
  expect(message).toHaveTextContent("Receipt unconfirmed");
  expect(message).not.toHaveTextContent(/projects|race-[0-9a-f]{32}/);
  expect(race("create")).toBeDisabled();
  absent("registered");
  const before = reads();
  fireEvent.click(race("recheck"));
  await waitFor(() => expect(race("error")).toHaveTextContent("original receipt remains unconfirmed"));
  expect(reads()).toBe(before + 1);
  expect(submissions()).toHaveLength(1);
  absent("registered");
});

it("separates an exact receipt from incomplete task projection, then reads the original group once more", async () => {
  let partial = true;
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<Snapshot>(cmd, args);
    if (cmd === "orchestration_subscribe" && reply.tasks.some((row) => row.openRaceId) && partial) {
      partial = false;
      return { ...reply, tasks: reply.tasks.slice(0, -1) };
    }
    return reply;
  });
  await open();
  await review();
  send();
  expect(await screen.findByTestId("fleet-race-error")).toHaveTextContent("has not confirmed all 3 registrations");
  absent("registered");
  fireEvent.click(race("recheck"));
  expect(await screen.findByTestId("fleet-race-registered")).toHaveTextContent("3 tasks registered");
  expect(submissions()).toHaveLength(1);
});

it.each(["missing", "detached"])("requires the original explicit main label on a %s subscription", async (kind) => {
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<Snapshot>(cmd, args);
    if (cmd === "orchestration_subscribe") reply.windowLabel = kind === "missing" ? undefined : "detached";
    return reply;
  });
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141", {}, { timeout: 15000 });
  expect(fleet.getState().capabilities).not.toContain("race.create");
  absent("create");
});

it.each(["permission", "window", "lock", "epoch", "subscription", "project", "revision", "base", "scope", "error"])(
  "withdraws the outstanding review after a transient change of %s",
  async (change) => {
    await open();
    await review();
    act(() => {
      const prior = fleet.getState();
      const user = vault.getState();
      if (change === "permission") fleet.setState({ capabilities: ["run.tools"] });
      if (change === "window") fleet.setState({ windowLabel: "detached" });
      if (change === "lock") vault.setState({ state: "locked" });
      if (change === "epoch") vault.setState({ securityEpoch: user.securityEpoch + 1 });
      if (change === "subscription") fleet.setState({ subscriptionId: "sub-replacement" });
      if (change === "project") fleet.setState({ runs: prior.runs.map((row) => ({ ...row, projectId: "/other" })) });
      if (change === "revision") fleet.setState({ tasks: prior.tasks.map((row) => ({ ...row, revision: "7" })) });
      if (change === "base") fleet.setState({ tasks: prior.tasks.map((row) => ({ ...row, baseCommit: "a".repeat(40) })) });
      if (change === "scope") fleet.setState({ tasks: prior.tasks.map((row) => ({ ...row, requestedScope: ["worktree:read"] })) });
      if (change === "error") fleet.setState({ error: "retry" });
      vault.setState(user, true);
      fleet.setState(prior, true);
    });
    await waitFor(() => expect(dialog()).toBeNull());
    expect(submissions()).toEqual([]);
    expect(race("models")).toHaveValue("");
    expect(race("limit")).toHaveValue("");
    expect(screen.getByTestId("fleet-tools-close")).toBeEnabled();
  },
);

it("discards the former reply after withdrawal even during a new review", async () => {
  let release!: () => void;
  const queued = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (args?.request?.command === "race.create") await queued;
    return reply;
  });
  await open();
  await review();
  send();
  await waitFor(() => expect(submissions()).toHaveLength(1));
  expect(race("create")).toBeDisabled();
  act(() => {
    const saved = fleet.getState().capabilities;
    fleet.setState({ capabilities: ["run.tools"] });
    fleet.setState({ capabilities: saved });
  });
  await waitFor(() => expect(screen.getByTestId("fleet-tools-close")).toBeEnabled());
  await review();
  await act(async () => { release(); });
  expect(dialog()).toBeInTheDocument();
  absent("registered");
  absent("error");
  expect(submissions()).toHaveLength(1);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
});

it("does not repeat or disclose an ambiguous IPC failure", async () => {
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.command === "race.create") throw new Error("/private/root/user.secret");
    return invokeOrchestration(cmd, args);
  });
  await open();
  await review();
  send();
  expect(await screen.findByTestId("fleet-race-error")).toHaveTextContent("Receipt unconfirmed");
  expect(document.body).not.toHaveTextContent("user.secret");
  expect(submissions()).toHaveLength(1);
  absent("registered");
});

it("requires fresh approval after a definite root refusal and never displays the project in the receipt", async () => {
  let refused = false;
  invoke.mockImplementation(async (cmd, args) => {
    if (!refused && args?.request?.command === "race.create") {
      refused = true;
      return { ok: false, requestId: args.request.requestId,
        error: { code: "INVALID_INPUT", messageKey: "orch.error.invalidRepoRoot", retryable: false } };
    }
    return invokeOrchestration(cmd, args);
  });
  await open();
  await review();
  send();
  const notice = await screen.findByTestId("fleet-race-error");
  expect(notice).toHaveTextContent("repository root could not be verified");
  expect(notice).not.toHaveTextContent("/qa/projects/race-start");
  expect(race("models")).toHaveValue(models.join("\n"));
  absent("registered");
  fireEvent.click(race("create"));
  await screen.findByTestId("confirm-dialog-message");
  expect(submissions()).toHaveLength(1);
  send();
  expect(await screen.findByTestId("fleet-race-registered")).toHaveTextContent("3 tasks registered");
  expect(submissions()).toHaveLength(2);
  expect(submissions()[1].requestId).not.toBe(submissions()[0].requestId);
});

it("keeps an uncertain response while an event-triggered read is still loading", async () => {
  let publish!: () => void;
  const held = new Promise<void>((resolve) => { publish = resolve; });
  let wait = false;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe" && wait) await held;
    const reply = await invokeOrchestration(cmd, args);
    if (args?.request?.command === "race.create") {
      wait = true;
      void fleet.getState().refresh();
      return { ok: true, requestId: args.request.requestId, seq: "13", result: {} };
    }
    return reply;
  });
  await open();
  await review();
  send();
  await waitFor(() => expect(fleet.getState().loading).toBe(true));
  expect(screen.getByTestId("fleet-tools-close")).toBeDisabled();
  await act(async () => { publish(); });
  expect(await screen.findByTestId("fleet-race-error")).toHaveTextContent("Receipt unconfirmed");
  absent("registered");
  expect(submissions()).toHaveLength(1);
});
