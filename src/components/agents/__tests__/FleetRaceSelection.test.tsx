import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { ORCHESTRATION_PROTOCOL_V1, type OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const el = (name: string) => screen.getByTestId("fleet-" + name);
const get = (name: string) => el("race-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-race-" + name)).toBeNull();
const click = (name: string) => fireEvent.click(get(name));
const select = (value: string) => fireEvent.change(get("candidate"), { target: { value } });
const dialog = () => screen.queryByTestId("confirm-dialog-message");
const confirm = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const commands = () => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" ? [args.request] : []);
const submissions = () => commands().filter((request) => request.command === "race.select");
const reads = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe").length;

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=race-select");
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
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  await screen.findByTestId("fleet-tools-modal");
}

async function review(value = "T-201") {
  select(value);
  get("choose").focus();
  click("choose");
  await screen.findByTestId("confirm-dialog-message");
}

it("never preselects a completed contestant, then asks separately and restores focus on cancellation", async () => {
  await open();
  for (const button of screen.getAllByRole("button", { name: /Select winner/ })) expect(button).toBeDisabled();
  expect(get("candidate")).toHaveValue("");
  expect(get("contest")).toHaveTextContent("race-preview-01");
  expect(get("contest")).toHaveTextContent("cedar");
  expect(get("contest")).toHaveTextContent("maple");
  expect(get("candidate").querySelector('[value="T-203"]')).toBeDisabled();
  await review();
  expect(dialog()).toHaveTextContent("run-billing-1");
  expect(dialog()).toHaveTextContent("race-preview-01");
  expect(dialog()).toHaveTextContent("T-201");
  expect(dialog()).toHaveTextContent("disp-cedar");
  expect(dialog()).toHaveTextContent("No merge");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(submissions()).toEqual([]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(get("choose")).toHaveFocus());
  expect(el("tools-close")).toBeEnabled();
  expect(submissions()).toEqual([]);
});

it("sends one pinned choice, verifies its readback and displays only the preserved count", async () => {
  await open();
  await review("T-202");
  const before = reads();
  const approve = screen.getByTestId("confirm-dialog-confirm");
  const stop = fleet.subscribe((state, previous) => {
    if (previous.loading && !state.loading) fleet.setState({ usageLoading: false });
  });
  fireEvent.click(approve);
  fireEvent.click(approve);
  const receipt = await screen.findByTestId("fleet-race-receipt").finally(stop);
  expect(receipt).toHaveTextContent("T-202");
  expect(receipt).toHaveTextContent("disp-maple");
  expect(receipt).toHaveTextContent("Preserved worktrees · 2");
  expect(receipt).toHaveTextContent("No merge");
  expect(receipt).toHaveFocus();
  expect(el("tools-modal")).not.toHaveTextContent("qa-private");
  expect(el("tools-close")).toBeEnabled();
  absent("choose");
  expect(reads()).toBe(before + 1);
  expect(submissions()).toHaveLength(1);
  expect(submissions()[0].params).toEqual({
    generation: "browser-stub-gen-1", runId: "run-billing-1", raceId: "race-preview-01",
    winnerTaskId: "T-202", expectedDispatchId: "disp-maple",
  });
  expect(commands().filter((request) => /merge|delivery|publish|discard/.test(request.command))).toEqual([]);
  act(() => fleet.setState({ subscriptionId: "another" }));
  absent("receipt");
});

it("does not let completed labels or an old subscription without private dispatch evidence enable selection", async () => {
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  snapshot.tasks = snapshot.tasks.map((row) => ({ ...row, raceDispatchId: null }));
  invoke.mockResolvedValueOnce(snapshot);
  await open();
  for (const button of screen.queryAllByRole("button", { name: /Select winner/ })) expect(button).toBeDisabled();
  expect(get("blocked")).toHaveTextContent("No verified successful dispatch");
  expect(submissions()).toEqual([]);
});

it("requires an explicitly identified main window even when the compatibility layer defaults its label", async () => {
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  delete snapshot.windowLabel;
  invoke.mockResolvedValueOnce(snapshot);
  await open();
  expect(fleet.getState().windowLabel).toBe("main");
  expect(fleet.getState().capabilities).not.toContain("race.select");
  absent("choose");
});

it("rejects contradictory success without exposing any path and does not send another choice", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=race-select&raceReceipt=conflict");
  await open();
  await review();
  confirm();
  const receipt = await screen.findByTestId("fleet-race-receipt");
  expect(receipt).toHaveAttribute("role", "alert");
  expect(receipt).toHaveTextContent("Could not verify");
  expect(el("tools-modal")).not.toHaveTextContent("qa-private");
  expect(el("tools-modal")).not.toHaveTextContent("disp-other");
  expect(submissions()).toHaveLength(1);
  expect(get("choose")).toBeDisabled();
});

it("revokes an open confirmation even when the original subscription, actor or task returns in one render", async () => {
  await open();
  const state = fleet.getState();
  const identity = vault.getState();
  for (const change of [
    { subscriptionId: "replacement" }, { selectedTaskId: "T-142" }, { capabilities: ["run.tools"] },
    { windowLabel: "viewer" }, { connected: false }, { generation: "other" }, { error: "orch.error.resyncRequired" },
    { runs: state.runs.map((row) => ({ ...row, state: "frozen" as const })) },
    { tasks: state.tasks.map((row) => row.id === "T-201" ? { ...row, raceDispatchId: "disp-other" } : row) },
    { tasks: state.tasks.map((row) => row.id === "T-202" ? { ...row, revision: "4" } : row) },
  ]) {
    await review();
    const old = screen.getByTestId("confirm-dialog-confirm");
    act(() => { fleet.setState(change); fleet.setState(state, true); });
    fireEvent.click(old);
    await waitFor(() => expect(dialog()).toBeNull());
    expect(get("candidate")).toHaveValue("");
    expect(get("choose")).toBeDisabled();
  }
  for (const change of [{ state: "locked" as const }, { transitionPending: true }, { securityEpoch: identity.securityEpoch + 1 }]) {
    await review();
    act(() => { vault.setState(change); vault.setState(identity, true); });
    await waitFor(() => expect(dialog()).toBeNull());
    expect(get("candidate")).toHaveValue("");
  }
  expect(submissions()).toEqual([]);
});

it("never applies a late reply or frees a later confirmation after its subscription has changed", async () => {
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.command === "race.select") await hold;
    return invokeOrchestration(cmd, args);
  });
  await open();
  await review();
  const before = reads();
  confirm();
  await waitFor(() => expect(submissions()).toHaveLength(1));
  expect(el("tools-close")).toBeDisabled();
  act(() => fleet.setState({ subscriptionId: "new-sub" }));
  expect(get("candidate")).toHaveValue("");
  await review("T-202");
  await act(async () => { finish(); await hold; });
  expect(dialog()).toHaveTextContent("disp-maple");
  expect(el("tools-close")).toBeDisabled();
  absent("receipt");
  expect(reads()).toBe(before);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(el("tools-close")).toBeEnabled());
  expect(submissions()).toHaveLength(1);
});

it("does not claim success when the refreshed list still shows the old contest", async () => {
  const openContest = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  await open();
  await review();
  invoke.mockImplementation(async (cmd, args) => cmd === "orchestration_subscribe" ? openContest : invokeOrchestration(cmd, args));
  confirm();
  expect(await screen.findByTestId("fleet-race-receipt")).toHaveTextContent("Could not verify");
  expect(get("choose")).toBeDisabled();
  expect(submissions()).toHaveLength(1);
});

it("can record a winner in a settled run with only two contestants and no other existing tree", async () => {
  setLocale("zh-CN");
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") {
      const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
      snap.runs[0].state = "settled";
      snap.tasks = snap.tasks.filter((task) => task.id !== "T-203");
      for (const task of snap.tasks) {
        if (task.raceSelection) task.raceSelection = {
          ...task.raceSelection, contestantCount: 2, preservedLosingWorktreeCount: 0,
        };
      }
      return snap;
    }
    if (args?.request?.command === "race.select") {
      const reply = await invokeOrchestration<{ result: { preservedLosingWorktrees: string[] } }>(cmd, args);
      reply.result.preservedLosingWorktrees = [];
      return reply;
    }
    return invokeOrchestration(cmd, args);
  });
  await open();
  await review();
  expect(dialog()).toHaveTextContent("不会合并或发布");
  confirm();
  const receipt = await screen.findByTestId("fleet-race-receipt");
  expect(receipt).toHaveTextContent("已保留的工作树 · 0");
  expect(receipt).toHaveTextContent("未合并或发布");
  expect(submissions()).toHaveLength(1);
});

it("rejects a stale dispatch, generation, wrong run, failed contestant and replay in the browser fixture", async () => {
  const params = { generation: "browser-stub-gen-1", runId: "run-billing-1", raceId: "race-preview-01",
    winnerTaskId: "T-201", expectedDispatchId: "disp-cedar" };
  const send = (changes: Partial<typeof params>) => invokeOrchestration<{ ok: boolean }>("orchestration_request", {
    request: { protocol: ORCHESTRATION_PROTOCOL_V1, requestId: "test", command: "race.select", params: { ...params, ...changes } },
  });
  for (const patch of [{ generation: "old" }, { runId: "other" }, { raceId: "another" },
    { expectedDispatchId: "disp-maple" }, { winnerTaskId: "T-203", expectedDispatchId: "disp-willow" }]) {
    expect((await send(patch)).ok).toBe(false);
  }
  expect((await send({})).ok).toBe(true);
  expect((await send({})).ok).toBe(false);
});

it("ignores an intervening subscription even if it changes back before the closed result arrives", async () => {
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  await open();
  const original = fleet.getState().subscriptionId;
  const before = reads();
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") await hold;
    return invokeOrchestration(cmd, args);
  });
  await review();
  confirm();
  await waitFor(() => expect(reads()).toBe(before + 1));
  expect(el("tools-close")).toBeDisabled();
  expect(el("tools-modal")).toHaveTextContent("Checking the winner");
  act(() => {
    fleet.setState({ subscriptionId: "interrupted" });
    fleet.setState({ subscriptionId: original });
  });
  await act(async () => { finish(); await hold; });
  await waitFor(() => expect(el("tools-close")).toBeEnabled());
  absent("receipt");
  expect(submissions()).toHaveLength(1);
});

it("shows progress and leaves focus where the user moved it while waiting for a reply", async () => {
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  await open();
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.command === "race.select") await hold;
    return invokeOrchestration(cmd, args);
  });
  await review();
  confirm();
  await waitFor(() => expect(get("choose")).toHaveAttribute("aria-busy", "true"));
  expect(get("choose")).toBeDisabled();
  const close = el("tools-modal").querySelector<HTMLButtonElement>("header button")!;
  close.focus();
  expect(close).toHaveFocus();
  fireEvent.click(close);
  expect(el("tools-modal")).toBeInTheDocument();
  await act(async () => { finish(); await hold; });
  expect(await screen.findByTestId("fleet-race-receipt")).toHaveTextContent("Preserved worktrees · 2");
  expect(close).toHaveFocus();
  expect(submissions()).toHaveLength(1);
});

it.each([
  "match", "count", "sequence", "watermark", "replacement", "overlap", "second refresh",
])("checks %s when a winner event starts a refresh before the command reply", async (scenario) => {
  await open();
  await review("T-202");
  const before = fleet.getState();
  const count = reads();
  const seq = String(BigInt(before.watermarkSeq) + 1n);
  const raceId = "race-preview-01";
  let finish!: () => void;
  let renew!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  const firstRefresh = new Promise<void>((resolve) => { renew = resolve; });
  const overlap = scenario === "overlap" || scenario === "second refresh";
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request;
    if (request?.command === "events.since") return {
      ok: true, requestId: request.requestId, seq, result: { events: [{
        generation: before.generation, seq, runId: "run-billing-1", entityId: raceId, revision: "2",
        eventType: "race.winner_selected", createdAtMs: Date.now(), projection: {
          raceId, winnerTaskId: "T-202", winnerDispatchId: "disp-maple", preservedLosingWorktreeCount: scenario === "count" ? 1 : 2,
        },
      }] },
    };
    const reply = await invokeOrchestration<Record<string, unknown>>(cmd, args);
    if (overlap && cmd === "orchestration_subscribe" && reads() === count + 1) await firstRefresh;
    if (scenario === "watermark" && cmd === "orchestration_subscribe") return { ...reply, watermarkSeq: before.watermarkSeq };
    if (request?.command !== "race.select") return reply;
    await hold;
    return { ...reply, seq: scenario === "sequence" ? String(BigInt(seq) + 1n) : seq };
  });
  confirm();
  await waitFor(() => expect(submissions()).toHaveLength(1));
  if (overlap) {
    let syncing!: Promise<void>;
    await act(async () => { syncing = fleet.getState().syncEventsSince(); });
    await waitFor(() => expect(reads()).toBe(count + 1));
    await act(async () => { finish(); await hold; });
    absent("receipt");
    if (scenario === "second refresh") await act(async () => fleet.getState().refresh());
    await act(async () => { renew(); await syncing; });
  } else {
    await act(async () => fleet.getState().syncEventsSince());
    expect(fleet.getState().subscriptionId).not.toBe(before.subscriptionId);
    absent("receipt");
    if (scenario === "replacement") act(() => {
      const renewed = fleet.getState().subscriptionId;
      fleet.setState({ subscriptionId: "unrelated" });
      fleet.setState({ subscriptionId: renewed });
    });
    await act(async () => { finish(); await hold; });
  }
  if (scenario === "replacement" || scenario === "second refresh") absent("receipt");
  else if (scenario === "match" || scenario === "overlap") {
    expect(await screen.findByTestId("fleet-race-receipt")).toHaveTextContent("Preserved worktrees · 2");
    expect(get("receipt")).toHaveTextContent("disp-maple");
    expect(get("receipt")).toHaveFocus();
  } else {
    expect(await screen.findByTestId("fleet-race-receipt")).toHaveTextContent("Could not verify");
    expect(get("receipt")).not.toHaveTextContent("disp-maple");
  }
  expect(el("tools-modal")).not.toHaveTextContent("qa-private");
  expect(reads()).toBe(count + (scenario === "second refresh" ? 2 : 1));
  expect(submissions()).toHaveLength(1);
});

it.each(["en", "zh-CN"] as const)("reopens the recorded winner without replaying selection in %s", async (lang) => {
  setLocale(lang);
  await open();
  await review("T-202");
  confirm();
  await screen.findByTestId("fleet-race-receipt");
  absent("history");
  fireEvent.click(el("tools-close"));
  await act(async () => fleet.getState().refresh());
  fireEvent.click(el("run-tools"));
  const record = await screen.findByTestId("fleet-race-history");
  expect(record).toHaveTextContent("race-preview-01");
  expect(record).toHaveTextContent("T-202");
  expect(record).toHaveTextContent("disp-maple");
  expect(record).toHaveTextContent(lang === "en" ? "Other worktrees kept at selection time · 2" : "登记时保留了 2 个其他工作树");
  expect(record).toHaveTextContent(lang === "en" ? "does not merge" : "不会合并或发布");
  expect(record).not.toHaveTextContent(/qa-private|Compare callbacks|race\/preview/);
  expect(get("artifact")).toHaveTextContent(lang === "en" ? "Artifact registration · Complete" : "制品登记 · 完整");
  expect(get("artifact")).toHaveTextContent(lang === "en" ? "Local files and merge readiness were not checked" : "未核验本地内容或合入条件");
  expect(fleet.getState().tasks.every((row) => !("raceArtifact" in row))).toBe(true);
  absent("changes");
  absent("check-branch");
  get("compare").focus();
  click("compare");
  if (lang === "en") get("compare").blur();
  else el("tools-close").focus();
  await waitFor(() => expect(get("changes")).toHaveTextContent(lang === "en"
    ? "Added 2 · Deleted 1 · Modified 3 · Mode only 1 · Type changed 1" : "新增 2 · 删除 1 · 修改 3 · 仅权限变化 1 · 类型变化 1"));
  expect(lang === "en" ? get("compare") : el("tools-close")).toHaveFocus();
  expect(get("changes")).not.toHaveTextContent(/worktree|maple|qa-private|\.git/);
  absent("branch-report");
  expect(get("check-branch")).toHaveTextContent(lang === "en" ? "Check local branch main" : "核对本地分支 main");
  get("check-branch").focus();
  click("check-branch");
  expect(get("compare")).toBeDisabled();
  expect(get("check-branch")).toBeDisabled();
  await waitFor(() => expect(get("branch-report")).toHaveTextContent(lang === "en"
    ? "Changed paths on branch · 4. Overlapping winner paths · 2." : "分支改动涉及 4 条路径。胜者改动中有 2 条路径与之重叠。"));
  expect(get("branch-report")).not.toHaveTextContent(/private|maple|refs|worktree/);
  expect(get("check-branch")).toHaveFocus();
  expect(submissions()).toHaveLength(1);
  absent("receipt");
  absent("choose");
  act(() => vault.setState({ state: "locked" }));
  absent("history");
  absent("artifact");
  absent("changes");
  absent("branch-report");
  act(() => vault.setState({ state: "unlocked" }));
  absent("artifact");
  await act(async () => fleet.getState().refresh());
  expect(get("artifact")).toHaveTextContent(lang === "en" ? "Complete" : "完整");
  expect(submissions()).toHaveLength(1);
});

it("updates the registration independently and hides a mismatched dispatch after renewal", async () => {
  await open();
  await review();
  confirm();
  await screen.findByTestId("fleet-race-receipt");
  fireEvent.click(el("tools-close"));
  fireEvent.click(el("run-tools"));
  expect(await screen.findByTestId("fleet-race-artifact")).toHaveTextContent("Artifact registration · Partial");
  for (const [status, message] of [
    ["missing", "No record for this winning dispatch"], ["conflict", "Conflicting records"],
  ] as const) {
    invoke.mockImplementation(async (cmd, args) => {
      const reply = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
      if (cmd === "orchestration_subscribe") {
        for (const task of reply.tasks) {
          if (task.raceArtifact) task.raceArtifact.status = status;
        }
      }
      return reply;
    });
    await act(async () => fleet.getState().refresh());
    expect(get("history")).toHaveTextContent("disp-cedar");
    expect(get("artifact")).toHaveTextContent(message);
    absent("choose");
  }
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    if (cmd === "orchestration_subscribe") {
      for (const task of reply.tasks) {
        if (task.raceArtifact) task.raceArtifact.dispatchId = "another";
      }
    }
    return reply;
  });
  await act(async () => fleet.getState().refresh());
  expect(get("history")).toHaveTextContent("disp-cedar");
  absent("artifact");
  expect(submissions()).toHaveLength(1);
});

it("does not confirm or show history for a contradictory renewed winner", async () => {
  await open();
  await review();
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    if (cmd === "orchestration_subscribe") {
      for (const task of reply.tasks) {
        if (task.raceSelection) task.raceSelection.dispatchId = "replaced";
      }
    }
    return reply;
  });
  confirm();
  expect(await screen.findByTestId("fleet-race-receipt")).toHaveTextContent("Could not verify");
  absent("history");
  expect(submissions()).toHaveLength(1);
});

it("drops a late comparison across a momentary loss of the original subscription", async () => {
  await open();
  await review("T-202");
  confirm();
  await screen.findByTestId("fleet-race-receipt");
  fireEvent.click(el("tools-close"));
  await act(async () => fleet.getState().refresh());
  fireEvent.click(el("run-tools"));
  await screen.findByTestId("fleet-race-compare");
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = invokeOrchestration(cmd, args);
    if (cmd === "orchestration_artifact_retirement") await waiting;
    return reply;
  });
  click("compare");
  expect(get("compare")).toBeDisabled();
  await act(async () => {
    const id = fleet.getState().subscriptionId;
    fleet.setState({ subscriptionId: "sub-" + "a".repeat(32) });
    fleet.setState({ subscriptionId: id });
    release();
  });
  absent("changes");
  expect(submissions()).toHaveLength(1);
});

it("withholds comparison without its capability and keeps unverified replies private", async () => {
  await open();
  await review("T-202");
  confirm();
  await screen.findByTestId("fleet-race-receipt");
  fireEvent.click(el("tools-close"));
  await act(async () => fleet.getState().refresh());
  fireEvent.click(el("run-tools"));
  await screen.findByTestId("fleet-race-compare");
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<Record<string, unknown>>(cmd, args);
    return cmd === "orchestration_artifact_retirement" ? { ...reply, path: "/private/path" } : reply;
  });
  click("compare");
  await waitFor(() => expect(get("changes")).toHaveTextContent("Could not verify"));
  expect(get("changes")).not.toHaveTextContent(/private|Added/);
  act(() => fleet.setState({ capabilities: ["run.tools", "race.select"] }));
  absent("compare");
  absent("changes");
  expect(submissions()).toHaveLength(1);
});

it("forgets a pending branch check on transient loss of that capability", async () => {
  await open();
  await review("T-202");
  confirm();
  await screen.findByTestId("fleet-race-receipt");
  fireEvent.click(el("tools-close"));
  await act(async () => fleet.getState().refresh());
  fireEvent.click(el("run-tools"));
  await screen.findByTestId("fleet-race-compare");
  click("compare");
  await screen.findByTestId("fleet-race-check-branch");
  let resume!: () => void;
  const delayed = new Promise<void>((done) => { resume = done; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = invokeOrchestration(cmd, args);
    if (cmd === "orchestration_artifact_retirement") await delayed;
    return reply;
  });
  click("check-branch");
  expect(get("check-branch")).toBeDisabled();
  await act(async () => {
    const { capabilities } = fleet.getState();
    fleet.setState({ capabilities: capabilities.filter((v) => v !== "race.reviewBranch") });
    fleet.setState({ capabilities });
    resume();
  });
  absent("changes");
  absent("check-branch");
  absent("branch-report");
  expect(submissions()).toHaveLength(1);
});

async function textReview() {
  window.history.replaceState({}, "", "/?fleetFixture=race-select&raceFiles=text");
  await open();
  await review("T-202");
  confirm();
  await screen.findByTestId("fleet-race-receipt");
  fireEvent.click(el("tools-close"));
  await act(async () => fleet.getState().refresh());
  fireEvent.click(el("run-tools"));
  await screen.findByTestId("fleet-race-compare");
  click("compare");
  await screen.findByTestId("fleet-race-check-branch");
  absent("files-toggle");
  click("check-branch");
  await screen.findByTestId("fleet-race-files-toggle");
  absent("files");
}

it.each(["en", "zh-CN"] as const)("only reveals full text on request and removes it on hide and page exit in %s", async (lang) => {
  setLocale(lang);
  await textReview();
  get("files-toggle").focus();
  click("files-toggle");
  await screen.findByTestId("fleet-race-files");
  expect(get("files-toggle")).toHaveFocus();
  expect(get("files")).toHaveTextContent("src/callback.ts");
  expect(get("files")).toHaveTextContent("await submit();");
  expect(get("files")).toHaveTextContent(lang === "en" ? "Empty file" : "空文件");
  expect(get("files")).toHaveTextContent(lang === "en" ? "File absent" : "文件不存在");
  expect(JSON.stringify(fleet.getState())).not.toContain("await submit();");
  click("files-toggle");
  absent("files");
  click("files-toggle");
  await screen.findByTestId("fleet-race-files");
  fireEvent(window, new Event("pagehide"));
  absent("files");
  expect(submissions()).toHaveLength(1);
});

it("drops a file read after a brief interruption even if the old capability returns", async () => {
  await textReview();
  let resume!: () => void;
  const delayed = new Promise<void>((done) => { resume = done; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = invokeOrchestration(cmd, args);
    if (cmd === "orchestration_artifact_retirement") await delayed;
    return reply;
  });
  click("files-toggle");
  expect(get("files-toggle")).toBeDisabled();
  await act(async () => {
    const { capabilities } = fleet.getState();
    fleet.setState({ capabilities: capabilities.filter((v) => v !== "race.inspectFiles") });
    fleet.setState({ capabilities });
    resume();
  });
  absent("files");
  absent("files-toggle");
  absent("branch-report");
});

it.each(["en", "zh-CN"] as const)("rechecks the private proposal on demand and drops it with its reviewed files in %s", async (lang) => {
  setLocale(lang);
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  try {
    await textReview();
    absent("draft-check");
    click("files-toggle");
    await screen.findByTestId("fleet-race-draft-check");
    absent("draft");
    get("draft-check").focus();
    click("draft-check");
    expect(get("draft-check")).toBeDisabled();
    await screen.findByTestId("fleet-race-draft");
    expect(get("draft-check")).toHaveFocus();
    expect(get("draft")).toHaveTextContent(lang === "en" ? "No commit or reference was written." : "未写入提交或引用");
    expect(get("draft")).toHaveTextContent("refs/taomni/candidates/T-202/disp-maple");
    expect(get("draft")).toHaveTextContent("d42750e5d8f4da0d204a5a199dc2b7da187f3743");
    expect(get("draft")).toHaveTextContent("2023-11-14T22:13:20.000Z");
    click("files-toggle");
    absent("draft");
    absent("draft-check");
    click("files-toggle");
    await screen.findByTestId("fleet-race-draft-check");
    absent("draft");
    expect(submissions()).toHaveLength(1);
  } finally {
    vi.unstubAllGlobals();
  }
});

async function winnerFiles() {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  await textReview();
  click("files-toggle");
  await screen.findByTestId("fleet-race-files");
}

const commitCommands = () => invoke.mock.calls.flatMap(([cmd, args]) => {
  const action = args?.request?.command;
  return cmd === "orchestration_artifact_retirement" && action?.type?.endsWith("WinnerCommit") ? [action.type] : [];
});

it.each(["en", "zh-CN"] as const)("r2895 checks the original winner independently and saves once after separate confirmation in %s", async (lang) => {
  setLocale(lang);
  const en = lang === "en";
  try {
    await winnerFiles();
    if (!en) window.history.replaceState({}, "", "/?fleetFixture=race-select&raceFiles=text&raceCommit=uncertain");
    absent("commit-save");
    expect(get("commit-check")).toHaveAccessibleName(en ? "Check save result" : "核对保存结果");
    click("commit-check");
    expect(await screen.findByTestId("fleet-race-commit-result")).toHaveTextContent(en ? "Candidate commit not saved." : "尚未保存候选提交。");
    expect(get("branch-use")).toHaveTextContent(en ? "No worktree is using the base branch." : "未发现工作树正在使用基础分支。");
    expect(commitCommands()).toEqual(["checkWinnerCommit"]);
    click("draft-check");
    await screen.findByTestId("fleet-race-draft");
    get("commit-save").focus();
    click("commit-save");
    await screen.findByTestId("confirm-dialog-message");
    expect(dialog()).toHaveTextContent(en ? "This will not merge, move the base branch or push." : "不会合并、移动基础分支或推送。");
    expect(dialog()).toHaveTextContent("refs/taomni/candidates/T-202/disp-maple");
    expect(dialog()).toHaveTextContent("d42750e5d8f4da0d204a5a199dc2b7da187f3743");
    expect(dialog()).toHaveTextContent("main");
    expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
    await waitFor(() => expect(get("commit-save")).toHaveFocus());
    expect(commitCommands()).toEqual(["checkWinnerCommit", "reviewWinnerCommit"]);
    click("commit-save");
    const approve = await screen.findByTestId("confirm-dialog-confirm");
    fireEvent.click(approve);
    fireEvent.click(approve);
    const done = en ? "Candidate commit saved to a private local Git reference." : "候选提交已保存至本地私有 Git 引用。";
    expect(await screen.findByTestId("fleet-race-commit-result")).toHaveTextContent(en ? done : "无法确认保存结果，请核对后再操作。");
    expect(get("commit-check")).toHaveFocus();
    if (!en) expect(get("branch-use")).toHaveTextContent("无法确定是否有工作树正在使用基础分支。");
    absent("draft");
    absent("draft-check");
    absent("commit-save");
    click("files-toggle");
    absent("commit-result");
    click("files-toggle");
    await screen.findByTestId("fleet-race-commit-check");
    absent("draft-check");
    click("commit-check");
    expect(await screen.findByTestId("fleet-race-commit-result")).toHaveTextContent(done);
    expect(get("branch-use")).toHaveTextContent(en ? "No worktree is using the base branch." : "有工作树正在使用基础分支。");
    expect(commitCommands()).toEqual(["checkWinnerCommit", "reviewWinnerCommit", "reviewWinnerCommit", "saveWinnerCommit", "checkWinnerCommit"]);
  } finally {
    vi.unstubAllGlobals();
  }
});

it("recovers a lost private save acknowledgement after the base branch moved, without re-reading files or writing", async () => {
  try {
    await winnerFiles();
    window.history.replaceState({}, "", "/?fleetFixture=race-select&raceFiles=text&raceCommit=uncertain&raceBranch=movesOnRecheck");
    click("draft-check");
    await screen.findByTestId("fleet-race-commit-save");
    click("commit-save");
    fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
    expect(await screen.findByTestId("fleet-race-commit-result")).toHaveTextContent("Save result unconfirmed.");
    click("files-toggle");
    click("check-branch");
    await waitFor(() => expect(get("branch-report")).toHaveTextContent("The branch points to a different commit."));
    absent("files-toggle");
    absent("files");
    absent("draft-check");
    absent("commit-save");
    absent("commit-result");
    get("commit-check").focus();
    click("commit-check");
    expect(await screen.findByTestId("fleet-race-commit-result")).toHaveTextContent("Candidate commit saved");
    expect(get("commit-check")).toHaveFocus();
    expect(get("branch-use")).toHaveTextContent("A worktree is using the base branch.");
    expect(get("commit-result").parentElement).toHaveTextContent("does not grant exclusive access or allow a merge");
    expect(commitCommands()).toEqual(["reviewWinnerCommit", "saveWinnerCommit", "checkWinnerCommit"]);
    expect(dialog()).toBeNull();
    absent("draft-check");
    absent("commit-save");
  } finally {
    vi.unstubAllGlobals();
  }
});

const revokeCommit = ["race.saveCommit", "race.previewCommit", "race.inspectFiles", "subscription", "vault", "revision"];

it.each(revokeCommit)("r2895 revokes the open commit confirmation on a transient change to %s", async (change) => {
  try {
    await winnerFiles();
    click("draft-check");
    await screen.findByTestId("fleet-race-commit-save");
    click("commit-save");
    const approve = await screen.findByTestId("confirm-dialog-confirm");
    act(() => {
      if (change === "vault") {
        const before = vault.getState();
        vault.setState({ transitionPending: true });
        vault.setState(before, true);
        return;
      }
      const before = fleet.getState();
      if (change === "revision") fleet.setState({
        tasks: before.tasks.map((task) => task.id === "T-202" ? { ...task, revision: "4" } : task),
      });
      else if (change === "subscription") fleet.setState({ subscriptionId: "replacement" });
      else fleet.setState({ capabilities: before.capabilities.filter((v) => v !== change) });
      fleet.setState(before, true);
    });
    await waitFor(() => expect(dialog()).toBeNull());
    fireEvent.click(approve);
    absent("files");
    absent("commit-result");
    expect(commitCommands()).toEqual(["reviewWinnerCommit"]);
  } finally {
    vi.unstubAllGlobals();
  }
});
