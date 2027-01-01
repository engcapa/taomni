import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseCapabilities, sshTreeAction, sshRevisionAction, sftpVerifyAction, readDatabaseCatalog } from "../../../lib/orchestration/databaseSession";
import { checkedRemoteHistory, readRemoteCatalog, reviewRemote, startTree } from "../../../lib/orchestration/remoteSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { remoteTarget, treeTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const url = window.location.href;
const locale = getLocale();
const operations = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_remote_session")
  .map(([, args]) => args.request.command);
const accept = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session");
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(sftp: boolean) {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(sftp ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
}

async function load(sftp: boolean) {
  await open(sftp);
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", remoteTarget(sftp).targetRef);
  expect(id("db-selection")).toHaveTextContent("release_reader@release.invalid:22");
  expect(id("db-selection")).toHaveTextContent(remoteTarget(sftp).ssh.hostKeySha256);
}

it("requires a separate host identity decision and rechecks the exact SSH operation before any connection", async () => {
  await load(false);
  expect(id("db-session")).toHaveTextContent("SSH project revision");
  expect(id("remote-pin")).toHaveTextContent("a".repeat(40));
  expect(id("db-history")).toHaveTextContent("restricted account");
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("trusted channel");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(operations().some((c) => c.type === "start")).toBe(false);
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { accept(); });
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("/srv/taomni/example");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("a".repeat(40));
  expect(operations().some((c) => c.type === "start")).toBe(false);
  await act(async () => { accept(); });
  expect(operations().filter((c) => c.type === "start")).toEqual([{
    type: "start", review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", confirmed: true, acknowledgeHostChange: true,
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("fleet-remote-pin")).toBeNull();
  expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_database_session")).toBe(false);
});

it("shows the exact SFTP file and expected digest, drops the dialog on Vault lock and sends no bytes", async () => {
  await load(true);
  expect(id("db-session")).toHaveTextContent("SFTP file verification");
  expect(id("db-selection")).toHaveTextContent("/release.bin");
  expect(id("remote-pin")).toHaveTextContent("1024 bytes");
  expect(id("db-history")).toHaveTextContent("remote outcome is unknown");
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("b".repeat(64));
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-remote-pin")).toBeNull();
  expect(operations().some((c) => c.type === "start")).toBe(false);
  act(() => {
    setLocale("zh-CN");
    vault.setState({ transitionPending: false, securityEpoch: 7 });
  });
  await screen.findByTestId("fleet-db-list");
  expect(id("db-session")).toHaveTextContent("SFTP 文件核对");
  expect(JSON.stringify(fleet.getState())).not.toContain("release.bin");
});

it.each(["ssh-revision", "sftp-verify"])("grants a single explicit %s scope without database or model access", async (mode) => {
  await open(false);
  const other = mode === "ssh-revision" ? "sftp-verify" : "ssh-revision";
  const action = mode === "ssh-revision" ? sshRevisionAction : sftpVerifyAction;
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Compare the approved release");
  fireEvent.click(id("request-" + mode));
  expect(id("request-" + other)).toBeDisabled();
  expect(id("request-redis-version")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(action);
  fireEvent.click(id("new-run-submit"));
  const decision = await screen.findByTestId("fleet-approve-" + mode);
  expect(screen.queryByTestId("fleet-approve-" + other)).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(decision);
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", action]));
});

it("rejects opaque receipt, host, protocol, directory, size and credential substitutions", async () => {
  const route = { mode: "direct" } as const;
  for (const sftp of [false, true]) {
    const target = remoteTarget(sftp);
    const action = sftp ? sftpVerifyAction : sshRevisionAction;
    const catalog = { ...binding, status: "catalog", route, targets: [target] };
    for (const patch of [{ hostKeySha256: "SHA256:" + "A".repeat(43) }, { root: "/tmp" }, { fileName: "../invalid" },
      { fileSha256: "0".repeat(64) }, { bytes: 8_388_609 }, { expectedRevision: "HEAD" }, { passwordRef: "vault:fake" }]) {
      invoke.mockResolvedValueOnce({ ...catalog, targets: [{ ...target, ssh: { ...target.ssh, ...patch } }] });
      await expect(readRemoteCatalog(binding, action)).rejects.toThrow();
    }
    invoke.mockResolvedValueOnce(catalog);
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
    invoke.mockResolvedValueOnce(catalog);
    const { targets } = await readRemoteCatalog(binding, action);
    for (const changed of [{ hostChanged: undefined }, { taskId: "other" }, { target: { ...target, host: "other.invalid" } },
      { route: { mode: "settings" } }, { expiresAtMs: 1 }]) {
      invoke.mockResolvedValueOnce({ ...binding, status: "review", target, review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252",
        expiresAtMs: Date.now() + 45000, hostChanged: false, route, ...changed });
      await expect(reviewRemote(binding, targets[0], route, action)).rejects.toThrow();
    }
  }
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "sftp.verify"], "main", { sshRevision: true }) };
  const plan = { objective: "check", projectId: "p", baseRef: "main", leadAgent: "Codex", remoteCheck: sshRevisionAction } as const;
  expect(planScope(plan, ctx)).toEqual(["worktree:read", sshRevisionAction]);
  expect(planScope({ ...plan, remoteCheck: sftpVerifyAction }, ctx)).toBeNull();
  for (const patch of [{ requestModel: true }, { requestMysql: true }, { workspaceAction: "workspace.test" as const }, { allowWrite: true }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
});

function treeMode(mode = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=" + mode);
  vault.setState({ state: "unlocked", requiresUnlock: false, transitionPending: false });
}

async function reviewTree(mode = "1") {
  treeMode(mode);
  await open(false);
  expect(id("db-session")).toHaveTextContent("SSH project tree");
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", treeTarget().targetRef);
  expect(id("remote-pin")).toHaveTextContent(treeTarget().ssh.expectedTree);
  expect(id("db-session")).toHaveTextContent("Expected Git tree ID");
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("trusted channel");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { accept(); });
  const message = screen.getByTestId("confirm-dialog-message");
  for (const detail of ["uncommitted changes", ...Object.values(treeTarget().ssh)]) {
    expect(message).toHaveTextContent(detail);
  }
  expect(screen.getByTestId("confirm-dialog-confirm")).toHaveTextContent("Compare the tree once");
  expect(operations().some((op) => op.type === "start")).toBe(false);
}

it("requires the tree grant even after accepting the host key and sends only the reviewed tuple", async () => {
  await reviewTree();
  const { targetRef, ssh } = treeTarget();
  const treeOwner = fleet.getState().subscriptionId;
  expect(operations().find((op) => op.type === "review")).toEqual({
    type: "review", targetRef, treeOwner, route: { mode: "settings" },
  });
  await act(async () => { accept(); });
  expect(operations().filter((op) => op.type === "start")).toEqual([{
    type: "start", review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", confirmed: true, acknowledgeHostChange: true,
    acknowledgeTree: { confirmed: true, treeOwner, targetRef, ...ssh },
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("fleet-remote-pin")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain(ssh.expectedTree);
});

it("shows the operator's exact directory and returns it only with the second approval", async () => {
  await reviewTree("subtree");
  expect(id("remote-directory")).toHaveTextContent("docs/guide");
  const message = screen.getByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("docs/guide");
  expect(message).toHaveTextContent("subtree");
  expect(message).toHaveTextContent("without the path");
  const { targetRef, ssh } = treeTarget();
  const treeOwner = fleet.getState().subscriptionId;
  await act(async () => { accept(); });
  expect(operations().filter((op) => op.type === "start")).toEqual([{
    type: "start", review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", confirmed: true, acknowledgeHostChange: true,
    acknowledgeTree: { confirmed: true, treeOwner, targetRef, ...ssh, treeDirectory: "docs/guide" },
  }]);
  expect(screen.queryByTestId("fleet-remote-directory")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("docs/guide");
});

it("rejects invalid subtree pins and refuses to review a different path or the whole tree", async () => {
  const base = treeTarget();
  const withDirectory = (treeDirectory: unknown) => ({ ...base, ssh: { ...base.ssh, treeDirectory } });
  const route = { mode: "direct" } as const;
  const list = (value: unknown) => ({ ...binding, status: "catalog", route, targets: [withDirectory(value)] });
  for (const value of [null, 7, "", ".", "/docs", ".git", "../x", "a//b", "a/", "a..b", "x.", "-c", "docs/*", "x y",
    "x\ny", "x".repeat(97), "x/".repeat(8) + "y", ("x".repeat(85) + "/").repeat(2) + "y".repeat(84)]) {
    invoke.mockResolvedValueOnce(list(value));
    await expect(readRemoteCatalog(binding, sshTreeAction)).rejects.toThrow();
  }
  const selected = { ...base, ssh: { ...base.ssh, treeDirectory: "docs/guide" } };
  invoke.mockResolvedValueOnce(list("docs/guide"));
  await expect(readRemoteCatalog(binding, sshTreeAction)).resolves.toMatchObject({ targets: [selected] });
  for (const target of [base, withDirectory("docs/help")]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", route, target, treeOwner: "main",
      review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", expiresAtMs: Date.now() + 45000, hostChanged: false });
    await expect(reviewRemote(binding, selected, route, sshTreeAction, "main")).rejects.toThrow();
  }
});

const familiar = "56c313b9-99ba-4266-80ad-421c341c8cee";
const fresh = "08e531c2-53ef-49d2-a628-26cf8a2e5313";

function treeHistory(fault: string) {
  let received = 0;
  let startedAtMs = 0;
  invoke.mockImplementation(async (cmd, args) => {
    const command = args?.request?.command;
    if (cmd !== "orchestration_remote_session") return invokeOrchestration(cmd, args);
    const operationId = fault === "reused" ? familiar : fresh;
    if (command.type === "start") {
      startedAtMs = Date.now();
      return { ...binding, status: "started", operationId, review: command.review,
        treeTarget: treeTarget().targetRef, expiresAtMs: startedAtMs + 45000 };
    }
    if (command.type === "history" && startedAtMs) {
      received++;
      const start = fault === "before approval" ? startedAtMs - 10000 : startedAtMs;
      const altered = fault === "deadline" || (fault === "poll" && received > 1);
      return { ...binding, status: "history", items: [{ operationId, dispatchId: binding.dispatchId,
        startedAtMs: start, updatedAtMs: fault === "backwards" ? start - 1 : start,
        expiresAtMs: startedAtMs + (altered ? 44000 : 45000), state: "permissions" }] };
    }
    return invokeOrchestration(cmd, args);
  });
  return () => received;
}

it.each(["reused", "deadline", "before approval", "backwards", "poll"])(
  "does not confirm an SSH tree comparison from a changed %s receipt", async (fault) => {
    await reviewTree();
    const reads = treeHistory(fault);
    await act(async () => { accept(); });
    expect(screen.queryByTestId("fleet-db-notice")).toHaveTextContent("Could not verify");
    expect(id("db-history")).toBeEmptyDOMElement();
    expect(id("db-list")).toBeDisabled();
    expect(reads()).toBe(fault === "reused" ? 0 : fault === "poll" ? 2 : 1);
    expect(operations().filter((op) => op.type === "start")).toHaveLength(1);
  },
);

it("requires an explicit history refresh when the tree preview reuses the old operation", async () => {
  await reviewTree();
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=stale");
  const previous = operations().filter((op) => op.type === "history").length;
  await act(async () => { accept(); });
  expect(id("db-notice")).toHaveTextContent("without reconnecting");
  expect(id("db-history")).toBeEmptyDOMElement();
  expect(operations().filter((op) => op.type === "history")).toHaveLength(previous);
  await act(async () => { fireEvent.click(id("db-refresh")); });
  expect(id("db-history")).toHaveTextContent(familiar);
  expect(id("db-list")).toBeEnabled();
  expect(operations().filter((op) => op.type === "start")).toHaveLength(1);
});

it("keeps live tree reads on the same timeline and never reopens a terminal record", () => {
  const now = Date.now();
  const request = { operationId: fresh, dispatchId: binding.dispatchId, expiresAtMs: now + 41000, notBeforeMs: now - 1000 };
  const row = { operationId: fresh, dispatchId: binding.dispatchId, expiresAtMs: request.expiresAtMs,
    startedAtMs: now - 500, updatedAtMs: now - 400, state: "reading" as const };
  const active = checkedRemoteHistory(request, [row]);
  const ready = { ...row, state: "ready" as const, updatedAtMs: now - 300 };
  const read = checkedRemoteHistory(active, [ready]);
  const used = { ...row, state: "consumed" as const, updatedAtMs: now - 200 };
  const completed = checkedRemoteHistory(read, [used]);
  expect(checkedRemoteHistory(completed, [used])).toEqual(completed);
  expect(() => checkedRemoteHistory(read, [row])).toThrow();
  expect(() => checkedRemoteHistory(read, [{ ...used, startedAtMs: now - 600 }])).toThrow();
  expect(() => checkedRemoteHistory(read, [{ ...used, dispatchId: "other" }])).toThrow();
  expect(() => checkedRemoteHistory(completed, [{ ...ready, updatedAtMs: now }])).toThrow();
  expect(() => checkedRemoteHistory(active, [])).toThrow();
  expect(() => checkedRemoteHistory(active, [{ ...used, updatedAtMs: now + 10000 }])).toThrow();
});

it("accepts a matching tree receipt across an automatic poll and a manual refresh", async () => {
  await reviewTree();
  const reads = treeHistory("valid");
  await act(async () => { accept(); });
  expect(id("db-history")).toHaveTextContent(fresh);
  await act(async () => { fireEvent.click(id("db-refresh")); });
  expect(reads()).toBeGreaterThan(2);
  expect(id("db-history")).toHaveTextContent(fresh);
  expect(screen.queryByTestId("fleet-db-notice")).toBeNull();
  expect(operations().filter((op) => op.type === "start")).toHaveLength(1);
});

it.each(["subscription", "vault", "capability", "epoch"])("withdraws an SSH tree review on %s change", async (change) => {
  await reviewTree();
  act(() => {
    if (change === "subscription") fleet.setState({ subscriptionId: "replacement" });
    if (change === "vault") vault.setState({ state: "locked", requiresUnlock: true });
    if (change === "epoch") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    if (change === "capability") fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "ssh.tree") });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(screen.queryByTestId("fleet-remote-pin")).toBeNull();
  expect(operations().some((op) => op.type === "start")).toBe(false);
});

it("grants tree access independently of the revision, SFTP and write scopes", async () => {
  treeMode();
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Compare the approved tree");
  fireEvent.click(id("request-ssh-tree"));
  expect(id("request-ssh-revision")).toBeDisabled();
  expect(id("request-sftp-verify")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent("ssh.verify_tree");
  fireEvent.click(id("new-run-submit"));
  const grant = await screen.findByTestId("fleet-approve-ssh-tree");
  expect(screen.queryByTestId("fleet-approve-ssh-revision")).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(grant);
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", sshTreeAction]));
  expect(await screen.findByTestId("fleet-db-session")).toHaveTextContent("The task has no active authorized worker");
  expect(screen.queryByTestId("fleet-approve-ssh-tree")).toBeNull();
  expect(screen.queryByTestId("fleet-db-list")).toBeNull();
});

it("rejects mixed pins, duplicate principals and stale or substituted tree receipts", async () => {
  const target = treeTarget();
  const route = { mode: "direct" } as const;
  const catalog = { ...binding, status: "catalog", route, targets: [target] };
  for (const patch of [{ root: "/srv/taomni/../example" }, { expectedTree: "A".repeat(40) }, { expectedTree: "0".repeat(64) },
    { expectedTree: "a".repeat(39) }, { expectedRevision: "b".repeat(40) }, { authenticator: "totp-v1" }, { fileName: "x" }]) {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [{ ...target, ssh: { ...target.ssh, ...patch } }] });
    await expect(readRemoteCatalog(binding, sshTreeAction)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...catalog, targets: [target, { ...target, id: "other", targetRef: "b".repeat(64) }] });
  await expect(readRemoteCatalog(binding, sshTreeAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog);
  await expect(readRemoteCatalog(binding, sshRevisionAction)).rejects.toThrow();
  await expect(reviewRemote(binding, target, route, sshTreeAction)).rejects.toThrow();
  const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
  const operationId = "56c313b9-99ba-4266-80ad-421c341c8cee";
  const expiresAtMs = Date.now() + 45000;
  for (const patch of [{ treeOwner: "other" }, { target: remoteTarget(false) }, { route: { mode: "settings" } }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", target, route, review, treeOwner: "main",
      expiresAtMs, hostChanged: false, ...patch });
    await expect(reviewRemote(binding, target, route, sshTreeAction, "main")).rejects.toThrow();
  }
  const start = { ...binding, status: "started", review, operationId, expiresAtMs, treeTarget: target.targetRef };
  for (const patch of [{ review: operationId }, { operationId: review }, { treeTarget: "b".repeat(64) }, { expiresAtMs: 1 }, { oid: "x" }]) {
    invoke.mockResolvedValueOnce({ ...start, ...patch });
    await expect(startTree(binding, review, target, "main", false, [])).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(start);
  expect(await startTree(binding, review, target, "main", false, [])).toMatchObject({ operationId, expiresAtMs, dispatchId: binding.dispatchId });
});

const treePlan = {
  projectId: "sample", objective: "Compare the approved tree", baseRef: "main",
  leadAgent: "Codex", remoteCheck: sshTreeAction,
} as const;

it("does not transfer a tree draft or selected approval between main subscriptions", async () => {
  treeMode();
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", treePlan.projectId);
  change("new-run-objective", treePlan.objective);
  fireEvent.click(id("request-ssh-tree"));
  expect(id("new-run-submit")).toBeEnabled();
  act(() => fleet.setState({ subscriptionId: "next" }));
  expect(id("new-run-submit")).toBeDisabled();
  fireEvent.click(id("request-ssh-tree"));
  fireEvent.click(id("request-ssh-tree"));
  expect(id("new-run-submit")).toBeEnabled();
  fireEvent.click(id("new-run-submit"));
  fireEvent.click(await screen.findByTestId("fleet-approve-ssh-tree"));
  expect(id("plan-approve")).toBeEnabled();
  act(() => fleet.setState({ subscriptionId: "replaced" }));
  expect(id("approve-ssh-tree")).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  expect(id("plan-cancel")).toBeEnabled();
  act(() => vault.setState({ state: "empty" }));
  expect(screen.queryByTestId("fleet-approve-ssh-tree")).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "run.approve")).toBe(false);
});

it.each(["empty", "locked", "transition", "epoch", "subscription", "capability"])(
  "refuses a tree plan outside the original unlocked context (%s)", async (reason) => {
    treeMode();
    await fleet.getState().refresh();
    const previous = fleet.getState().selectedTaskId;
    if (reason === "empty") vault.setState({ state: "empty" });
    if (reason === "locked") vault.setState({ state: "locked" });
    if (reason === "transition") vault.setState({ transitionPending: true });
    const attempt = vi.fn(async () => {
      if (reason === "epoch") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
      if (reason === "subscription") fleet.setState({ subscriptionId: "replaced" });
      if (reason === "capability") fleet.setState({ capabilities: [] });
      return { ok: true, result: { runId: "other", taskId: "wrong" } };
    });
    invoke.mockImplementationOnce(attempt);
    expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(false);
    expect(attempt).toHaveBeenCalledTimes(["empty", "locked", "transition"].includes(reason) ? 0 : 1);
    expect(fleet.getState().selectedTaskId).toBe(previous);
  },
);

it("requires exact tree intent and refuses a stale approval result without reloading the new owner's view", async () => {
  treeMode();
  await fleet.getState().refresh();
  expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(true);
  const task = fleet.getState().tasks.find((item) => item.planOnly && item.requestedScope?.includes(sshTreeAction))!;
  expect(task).toBeDefined();
  const approve = (scope: string[], project: string = treePlan.projectId) =>
    fleet.getState().approvePlan(task.runId, "approve", project, "main", scope);
  const scope = ["worktree:read", sshTreeAction];
  invoke.mockClear();
  expect(await approve(["worktree:read"])).toBe(false);
  expect(await approve(scope, "other")).toBe(false);
  vault.setState({ transitionPending: true });
  expect(await approve(scope)).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  vault.setState({ transitionPending: false });
  invoke.mockImplementationOnce(async () => {
    fleet.setState({ subscriptionId: "replaced" });
    return { ok: true, result: { runId: task.runId, decision: "approve", affectedTasks: 1 } };
  });
  expect(await approve(scope)).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(fleet.getState().subscriptionId).toBe("replaced");
});

function temporaryOwnerLoss(cause: string) {
  const before = fleet.getState();
  const user = vault.getState();
  try {
    if (cause === "subscription") fleet.setState({ subscriptionId: "other" });
    if (cause === "vault") vault.setState({ transitionPending: true });
    if (cause === "capability") fleet.setState({ capabilities: before.capabilities.filter((c) => c !== "ssh.tree") });
    if (cause === "approval") fleet.setState({ capabilities: before.capabilities.filter((c) => c !== "run.approve") });
    if (cause === "task") fleet.setState({ selectedTaskId: null });
    if (cause === "generation") fleet.setState({ generation: "different" });
    if (cause === "ambiguous") fleet.setState({ tasks: [...before.tasks, ...before.tasks] });
    if (cause === "project") fleet.setState({ runs: before.runs.map((r) => ({ ...r, projectId: "other" })) });
    if (cause === "hidden") {
      Object.defineProperty(document, "hidden", { configurable: true, value: true });
      document.dispatchEvent(new Event("visibilitychange"));
      Reflect.deleteProperty(document, "hidden");
      document.dispatchEvent(new Event("visibilitychange"));
    }
  } finally {
    fleet.setState(before, true);
    vault.setState(user, true);
  }
}

it.each(["subscription", "vault", "capability", "generation", "task", "project", "ambiguous", "hidden"])(
  "revokes the tree comparison on transient %s loss and requires a new target", async (cause) => {
    await reviewTree();
    const stale = screen.getByTestId("confirm-dialog-confirm");
    act(() => temporaryOwnerLoss(cause));
    await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
    fireEvent.click(stale);
    expect(screen.queryByTestId("fleet-remote-pin")).toBeNull();
    expect(screen.queryByTestId("fleet-db-target")).toBeNull();
    expect(operations().some((op) => op.type === "start")).toBe(false);
    await waitFor(() => expect(id("db-list")).toBeEnabled());
    fireEvent.click(id("db-list"));
    expect(await screen.findByTestId("fleet-db-target")).toHaveValue("");
  },
);

it("retains an unrelated capability update during a valid tree review", async () => {
  await reviewTree();
  act(() => fleet.setState({ capabilities: [...fleet.getState().capabilities].reverse() }));
  expect(screen.getByTestId("confirm-dialog-confirm")).toBeEnabled();
  await act(async () => { accept(); });
  expect(operations().filter((op) => op.type === "start")).toHaveLength(1);
});

it("cannot reopen the original target from a delayed tree catalog after transient withdrawal", async () => {
  treeMode();
  await open(false);
  let finish!: () => void;
  invoke.mockImplementation((cmd, args) => {
    if (cmd === "orchestration_remote_session" && args.request.command.type === "list") {
      return new Promise((resolve) => { finish = () => resolve(invokeOrchestration(cmd, args)); });
    }
    return invokeOrchestration(cmd, args);
  });
  fireEvent.click(id("db-list"));
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  act(() => temporaryOwnerLoss("vault"));
  await act(async () => { finish(); });
  expect(screen.queryByTestId("fleet-db-target")).toBeNull();
  expect(id("db-list")).toBeEnabled();
});

it("invalidates the selected tree draft and the independent approval across transient changes", async () => {
  treeMode();
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", treePlan.projectId);
  change("new-run-objective", treePlan.objective);
  fireEvent.click(id("request-ssh-tree"));
  expect(id("new-run-submit")).toBeEnabled();
  act(() => temporaryOwnerLoss("subscription"));
  expect(id("new-run-submit")).toBeDisabled();
  expect(screen.getByText(/Clear the tree selection/)).toBeVisible();
  expect(id("request-ssh-tree")).toBeChecked();
  fireEvent.click(id("request-ssh-tree"));
  expect(id("request-ssh-tree")).not.toBeChecked();
  fireEvent.click(id("request-ssh-tree"));
  fireEvent.click(id("new-run-submit"));
  fireEvent.click(await screen.findByTestId("fleet-approve-ssh-tree"));
  expect(id("plan-approve")).toBeEnabled();
  act(() => temporaryOwnerLoss("project"));
  expect(id("approve-ssh-tree")).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  expect(id("plan-cancel")).toBeEnabled();
});

it.each(["subscription", "generation", "vault", "capability", "hidden", "receipt", "task-switch"])(
  "does not select an unbound tree plan after a %s change", async (cause) => {
    treeMode();
    await fleet.getState().refresh();
    const old = fleet.getState().selectedTaskId;
    invoke.mockClear().mockImplementationOnce(async (cmd, args) => {
      const issued = await invokeOrchestration<{ requestId: string; result: { taskId: string } }>(cmd, args);
      if (cause === "receipt") issued.requestId = "other";
      else if (cause === "task-switch") issued.result.taskId = "T-141";
      else temporaryOwnerLoss(cause);
      return issued;
    });
    expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(false);
    expect(fleet.getState().selectedTaskId).toBe(old);
    if (cause !== "task-switch") expect(invoke).toHaveBeenCalledTimes(1);
  },
);

it.each(["receipt", "vault", "subscription", "task", "project", "ambiguous", "capability", "approval"])(
  "does not refresh with an unbound tree approval after %s changes", async (cause) => {
    treeMode();
    await fleet.getState().refresh();
    expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(true);
    const before = fleet.getState();
    const original = before.tasks.find((t) => t.id === before.selectedTaskId)!;
    invoke.mockClear().mockImplementationOnce(async (cmd, args) => {
      const issued = await invokeOrchestration<{ requestId: string }>(cmd, args);
      if (cause === "receipt") issued.requestId = "other";
      else temporaryOwnerLoss(cause);
      return issued;
    });
    expect(await before.approvePlan(original.runId, "approve", treePlan.projectId, "main", ["worktree:read", sshTreeAction])).toBe(false);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(fleet.getState().subscriptionId).toBe(before.subscriptionId);
  },
);

it("accepts only the refreshed original tree task after an acknowledged grant", async () => {
  treeMode();
  await fleet.getState().refresh();
  expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(true);
  const before = fleet.getState();
  const task = before.tasks.find((t) => t.id === before.selectedTaskId)!;
  expect(await before.approvePlan(task.runId, "approve", treePlan.projectId, "main", ["worktree:read", sshTreeAction])).toBe(true);
  const next = fleet.getState().tasks.find((t) => t.id === task.id)!;
  expect(next.planOnly).toBe(false);
  expect(next.revision).not.toBe(task.revision);
  expect(next.requestedScope).toEqual(["worktree:read", sshTreeAction]);
  expect(fleet.getState().selectedTaskId).toBe(task.id);
});

it.each(["vault", "subscription", "new run", "duplicate", "older revision", "no revision", "different task", "swapped scope"])(
  "rejects %s substitution during the refresh following a tree approval", async (change) => {
    treeMode();
    await fleet.getState().refresh();
    expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(true);
    const before = fleet.getState();
    const task = before.tasks.find((t) => t.id === before.selectedTaskId)!;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd !== "orchestration_subscribe") return invokeOrchestration(cmd, args);
      const snap = await invokeOrchestration<Pick<typeof before, "tasks" | "runs">>(cmd, args);
      if (change === "vault" || change === "subscription") temporaryOwnerLoss(change);
      const current = snap.tasks.find((t) => t.id === task.id)!;
      if (change === "new run") snap.runs = snap.runs.map((r) => r.id === task.runId ? { ...r, createdAtMs: r.createdAtMs + 1 } : r);
      if (change === "duplicate") snap.tasks.push({ ...current });
      if (change === "swapped scope") current.requestedScope = ["worktree:read", sshRevisionAction];
      if (change === "different task") current.createdAtMs += 1;
      if (change === "older revision") current.revision = "0";
      if (change === "no revision") current.revision = "";
      return snap;
    });
    expect(await before.approvePlan(task.runId, "approve", treePlan.projectId, "main", ["worktree:read", sshTreeAction])).toBe(false);
    expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === "run.approve")).toHaveLength(1);
  },
);

it("does not reuse a previous successful receipt for an identical new tree plan", async () => {
  treeMode();
  await fleet.getState().refresh();
  expect(await fleet.getState().createRunWithTasks(treePlan)).toBe(true);
  const state = fleet.getState();
  const task = state.tasks.find((t) => t.id === state.selectedTaskId)!;
  invoke.mockClear().mockImplementationOnce(async (_, args) => ({
    ok: true, requestId: args.request.requestId, result: { runId: task.runId, taskId: task.id },
  }));
  expect(await state.createRunWithTasks(treePlan)).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
});

it.each(["run.plan", "run.approve"])("consumes tree consent when %s returns the wrong request ID", async (command) => {
  treeMode();
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", treePlan.projectId);
  change("new-run-objective", treePlan.objective);
  fireEvent.click(id("request-ssh-tree"));
  invoke.mockImplementation(async (cmd, args) => {
    const response = await invokeOrchestration<{ requestId: string }>(cmd, args);
    return args?.request?.command === command ? { ...response, requestId: "unexpected" } : response;
  });
  fireEvent.click(id("new-run-submit"));
  if (command === "run.approve") {
    fireEvent.click(await screen.findByTestId("fleet-approve-ssh-tree"));
    fireEvent.click(id("plan-approve"));
  }
  const submit = id(command === "run.plan" ? "new-run-submit" : "plan-approve");
  expect(await screen.findByText(/check the existing plan/i)).toBeVisible();
  expect(submit).toBeDisabled();
  fireEvent.click(submit);
  expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === command)).toHaveLength(1);
});

it.each(["ssh-revision", "sftp-verify"])("withdraws a pending %s target during a transient owner change", async (mode) => {
  const sftp = mode === "sftp-verify";
  await load(sftp);
  fireEvent.click(id("db-review"));
  const stale = await screen.findByTestId("confirm-dialog-confirm");
  act(() => temporaryOwnerLoss(sftp ? "vault" : "subscription"));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-remote-pin")).toBeNull();
  fireEvent.click(stale);
  expect(operations().filter((c) => c.type === "start")).toHaveLength(0);
  await waitFor(() => expect(id("db-list")).toBeEnabled());
});

it.each(["ssh-revision", "sftp-verify"])("rechecks the %s draft and unsubmitted approval after transient loss", async (mode) => {
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "sample");
  change("new-run-objective", "Check a public release");
  fireEvent.click(id("request-" + mode));
  expect(id("new-run-submit")).toBeEnabled();
  const before = fleet.getState().capabilities;
  const capability = mode === "ssh-revision" ? "ssh.revision" : "sftp.verify";
  act(() => {
    fleet.setState({ capabilities: before.filter((item) => item !== capability) });
    fleet.setState({ capabilities: before });
  });
  expect(id("new-run-submit")).toBeDisabled();
  expect(id("request-" + mode)).toBeChecked();
  fireEvent.click(id("request-" + mode));
  fireEvent.click(id("request-" + mode));
  fireEvent.click(id("new-run-submit"));
  fireEvent.click(await screen.findByTestId("fleet-approve-" + mode));
  expect(id("plan-approve")).toBeEnabled();
  act(() => temporaryOwnerLoss("hidden"));
  expect(id("approve-" + mode)).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  expect(id("plan-cancel")).toBeEnabled();
  fireEvent.click(id("approve-" + mode));
  expect(id("plan-approve")).toBeEnabled();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  fireEvent.keyDown(await screen.findByTestId("fleet-new-run-objective"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByTestId("fleet-new-run-modal")).toBeNull());
  expect(id("approve-" + mode)).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  expect(id("plan-cancel")).toBeEnabled();
});

it.each([sshRevisionAction, sftpVerifyAction] as const)("blocks %s when the Vault or individual approval is unavailable", async (remoteCheck) => {
  await fleet.getState().refresh();
  const plan = { ...treePlan, remoteCheck };
  const state = fleet.getState();
  invoke.mockClear();
  vault.setState({ state: "empty" });
  expect(await state.createRunWithTasks(plan)).toBe(false);
  vault.setState({ state: "unlocked" });
  fleet.setState({ capabilities: state.capabilities.filter((key) => key !== "run.approve") });
  expect(await state.createRunWithTasks(plan)).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});

it.each([sshRevisionAction, sftpVerifyAction] as const)("checks the %s request ID before refreshing or selecting a new task", async (remoteCheck) => {
  await fleet.getState().refresh();
  const before = fleet.getState();
  invoke.mockClear().mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), requestId: "prior",
  }));
  expect(await before.createRunWithTasks({ ...treePlan, remoteCheck })).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(fleet.getState().selectedTaskId).toBe(before.selectedTaskId);
});

it.each(["run.plan", "run.approve"])("does not accept an SFTP task in place of an SSH %s receipt", async (phase) => {
  await fleet.getState().refresh();
  const input = { ...treePlan, remoteCheck: sshRevisionAction } as const;
  const state = fleet.getState();
  if (phase === "run.approve") expect(await state.createRunWithTasks(input)).toBe(true);
  const before = fleet.getState();
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== "orchestration_subscribe") return invokeOrchestration(cmd, args);
    const result = await invokeOrchestration<Pick<typeof before, "tasks">>(cmd, args);
    const refreshed = result.tasks.find((t) => t.requestedScope?.includes(sshRevisionAction) && t.id !== "T-141")!;
    refreshed.requestedScope = ["worktree:read", sftpVerifyAction];
    return result;
  });
  if (phase === "run.plan") {
    expect(await before.createRunWithTasks(input)).toBe(false);
    expect(fleet.getState().selectedTaskId).toBe(before.selectedTaskId);
  } else {
    const task = before.tasks.find((t) => t.id === before.selectedTaskId)!;
    expect(await before.approvePlan(task.runId, "approve", input.projectId, "main", ["worktree:read", sshRevisionAction])).toBe(false);
  }
  expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === phase)).toHaveLength(1);
});
