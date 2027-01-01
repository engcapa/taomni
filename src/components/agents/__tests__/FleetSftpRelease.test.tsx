import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, databaseTask, readDatabaseCatalog, sftpReleaseAction, sftpVerifyAction,
} from "../../../lib/orchestration/databaseSession";
import { readRemoteCatalog, reviewRemote, startRelease } from "../../../lib/orchestration/remoteSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { publicReleaseTarget, remoteTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const initialUrl = window.location.href;
const initialLocale = getLocale();
const target = publicReleaseTarget();
const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const op = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const binding = { generation: "browser-stub-gen-1", taskId: "T-142", dispatchId: "disp-142" };
const id = (name: string) => screen.getByTestId("fleet-" + name);
const ready = (name: string) => screen.findByTestId("fleet-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const commands = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_remote_session" && args.request.command.type === type).map(([, args]) => args.request.command);
const accept = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const reject = () => fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  setLocale(initialLocale);
  window.history.replaceState({}, "", initialUrl);
  vault.setState(vault.getInitialState(), true);
});

async function open(mode = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&publicRelease=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await ready("task-item-T-142"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
}

async function load() {
  click("db-list");
  await ready("db-target");
  change("db-target", target.targetRef);
  expect(id("db-selection")).toHaveTextContent("release_reader@release.invalid:22");
  expect(id("db-selection")).toHaveTextContent("/release.txt");
  expect(id("remote-pin")).toHaveTextContent("43 bytes");
  expect(id("remote-pin")).toHaveTextContent(target.ssh.fileSha256);
  expect(id("sftp-release-times")).toHaveTextContent("2024-01-01T00:00:00.000Z");
  expect(id("sftp-release-times")).toHaveTextContent("2024-01-02T00:00:00.000Z");
  expect(id("sftp-release-consent")).not.toBeChecked();
  expect(id("db-review")).toBeDisabled();
}

async function disclose() {
  click("sftp-release-consent");
  expect(id("db-review")).toBeEnabled();
  click("db-review");
  return screen.findByTestId("confirm-dialog-message");
}

it("requires one explicit plan scope and a separate owner decision before requesting a release", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await ready("new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check the public version");
  click("request-sftp-release");
  expect(id("request-sftp-verify")).toBeDisabled();
  expect(id("request-ssh-revision")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(sftpReleaseAction);
  expect(id("new-run-modal")).toHaveTextContent("only its version, channel and status");
  click("new-run-submit");
  const grant = await ready("approve-sftp-release");
  expect(absent("approve-sftp-verify")).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(grant);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, a]) => a?.request?.command === "run.approve")
    ?.[1].request.params.approvedScope).toEqual(["worktree:read", sftpReleaseAction]));
  expect(commands("start")).toHaveLength(0);
});

it("clears previous disclosure on route, target and cancellation and sends only the exact approved target reference", async () => {
  await open();
  await load();
  click("sftp-release-consent");
  click("db-route-direct");
  expect(id("sftp-release-consent")).not.toBeChecked();
  click("sftp-release-consent");
  change("db-target", "");
  expect(absent("sftp-release-consent")).toBeNull();
  change("db-target", target.targetRef);
  expect(id("sftp-release-consent")).not.toBeChecked();
  const message = await disclose();
  expect(message).toHaveTextContent("version, channel and status once");
  expect(message).toHaveTextContent("2024-01-02T00:00:00.000Z");
  expect(message).toHaveTextContent("43 bytes");
  expect(message).toHaveTextContent(target.ssh.fileSha256);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { reject(); });
  expect(commands("dismiss")).toEqual([{ type: "dismiss", review }]);
  expect(commands("start")).toHaveLength(0);
  expect(id("db-notice")).toHaveTextContent("No SFTP connection was opened");
  expect(id("sftp-release-consent")).not.toBeChecked();
  expect(id("db-review")).toBeDisabled();
  await waitFor(() => expect(id("sftp-release-consent")).toHaveFocus());
  await disclose();
  await act(async () => { accept(); });
  expect(commands("start")).toEqual([{
    type: "start", review, confirmed: true, acknowledgePublicRelease: { confirmed: true, targetRef: target.targetRef },
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not verify");
  expect(absent("db-selection")).toBeNull();
  expect(id("db-history")).toBeEmptyDOMElement();
  expect(id("db-list")).toBeDisabled();
  await act(async () => { click("db-refresh"); });
  expect(id("db-history")).toHaveTextContent("remote outcome is unknown");
  expect(commands("start")).toHaveLength(1);
  expect(JSON.stringify(fleet.getState())).not.toContain("release.txt");
});

it("requires independent fingerprint resolution and approval of the public projection", async () => {
  await open("host");
  await load();
  expect(await disclose()).toHaveTextContent("trusted channel");
  await act(async () => { accept(); });
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("/release.txt");
  expect(commands("start")).toHaveLength(0);
  await act(async () => { accept(); });
  expect(commands("start")).toEqual([{
    type: "start", review, confirmed: true, acknowledgeHostChange: true,
    acknowledgePublicRelease: { confirmed: true, targetRef: target.targetRef },
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not verify");
});

it("closes pending consent on a Vault transition and requires a fresh selection after unlock", async () => {
  await open();
  await load();
  await disclose();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(absent("sftp-release-consent")).toBeNull();
  expect(commands("start")).toHaveLength(0);
  act(() => {
    setLocale("zh-CN");
    vault.setState({ transitionPending: false, securityEpoch: 7 });
  });
  await ready("db-list");
  expect(id("db-session")).toHaveTextContent("SFTP 公开版本信息");
  expect(absent("db-selection")).toBeNull();
});

it("discards a delayed review when the active subscription changes", async () => {
  await open();
  await load();
  let resume!: () => void;
  const blocked = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_remote_session" && args.request.command.type === "review") await blocked;
    return invokeOrchestration(cmd, args);
  });
  click("sftp-release-consent");
  click("db-review");
  await waitFor(() => expect(commands("review")).toHaveLength(1));
  act(() => fleet.setState({ subscriptionId: "reconnected" }));
  await act(async () => resume());
  expect(absent("db-selection")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(commands("start")).toHaveLength(0);
});

it("keeps release handling independent from old verify settings and other run permissions", async () => {
  const base = ["run.plan", "sftp.release", "sftp.verify"];
  const capabilities = databaseCapabilities(base, "main", { sftpRelease: true });
  expect(capabilities).toContain("sftp.release");
  expect(capabilities).not.toContain("sftp.verify");
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan = { objective: "review", projectId: "p", baseRef: "main", leadAgent: "Codex", remoteCheck: sftpReleaseAction } as const;
  expect(planScope(plan, ctx)).toEqual(["worktree:read", sftpReleaseAction]);
  expect(planScope({ ...plan, remoteCheck: sftpVerifyAction }, ctx)).toBeNull();
  for (const invalid of [{ requestModel: true }, { requestMysql: true }, { allowWrite: true },
    { workspaceAction: "workspace.test" as const }, { requestFileStat: true }]) {
    expect(planScope({ ...plan, ...invalid }, ctx)).toBeNull();
  }
  for (const caps of [databaseCapabilities(base, "detached", { sftpRelease: true }),
    databaseCapabilities(base, "main", { sftpVerify: true })]) {
    expect(planScope(plan, { ...ctx, capabilities: caps })).toBeNull();
  }
  await open();
  const source = fleet.getState().tasks.find((task) => task.id === binding.taskId)!;
  expect(databaseTask(source, capabilities)).toBe(true);
  expect(databaseTask({ ...source, requestedScope: [...source.requestedScope!, sftpVerifyAction] }, capabilities)).toBe(false);
});

it("rejects altered file identity or metadata and forbids old verification grants from opening the release", async () => {
  const route = { mode: "settings" } as const;
  const catalog = { ...binding, status: "catalog", targets: [target], route };
  const loadOne = async (item: unknown) => {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [item] });
    await expect(readRemoteCatalog(binding, sftpReleaseAction)).rejects.toThrow();
  };
  await loadOne(remoteTarget(true));
  await loadOne({ ...target, classification: "internal" });
  await loadOne({ ...target, environment: "production" });
  await loadOne({ ...target, principal: "root" });
  for (const change of [{ root: "/other" }, { fileName: "other.txt" }, { bytes: 55 }, { bytes: 39 },
    { fileSha256: "0".repeat(64) }, { publicRelease: null }, { hostKeySha256: "bad" }, { password: "invalid" }]) {
    await loadOne({ ...target, ssh: { ...target.ssh, ...change } });
  }
  for (const changed of [{ format: "other" }, { rootModifiedSeconds: 0 }, { fileModifiedSeconds: 1e13 }, { field: "raw" }]) {
    await loadOne({ ...target, ssh: { ...target.ssh, publicRelease: { ...target.ssh.publicRelease, ...changed } } });
  }
  invoke.mockResolvedValueOnce({ ...catalog, targets: [target, { ...target, id: "other", targetRef: "c".repeat(64) }] });
  await expect(readRemoteCatalog(binding, sftpReleaseAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog);
  await expect(readRemoteCatalog(binding, sftpVerifyAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog);
  await expect(readDatabaseCatalog(binding, sftpReleaseAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog);
  const approved = (await readRemoteCatalog(binding, sftpReleaseAction)).targets[0];
  for (const changed of [{ dispatchId: "wrong" }, { route: { mode: "direct" } }, { target: { ...target, host: "other.invalid" } },
    { target: { ...target, ssh: { ...target.ssh, bytes: 44 } } }, { expiresAtMs: 1 }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", hostChanged: false, review, route, target,
      expiresAtMs: Date.now() + 45000, ...changed });
    await expect(reviewRemote(binding, approved, route, sftpReleaseAction)).rejects.toThrow();
  }
});

it("accepts only the exact correlated start receipt and never retries an unknown response", async () => {
  invoke.mockResolvedValueOnce({ ...binding, status: "catalog", targets: [target], route: { mode: "direct" } });
  const selected = (await readRemoteCatalog(binding, sftpReleaseAction)).targets[0];
  const base = { ...binding, status: "started", review, publicReleaseTarget: target.targetRef,
    operationId: op, expiresAtMs: Date.now() + 60000 };
  invoke.mockResolvedValueOnce(base);
  expect(await startRelease(binding, review, selected, false, [])).toMatchObject({ operationId: op, expiresAtMs: base.expiresAtMs, dispatchId: binding.dispatchId });
  for (const changed of [{ generation: "other" }, { review: op }, { taskId: "other" }, { operationId: "unknown" },
    { expiresAtMs: 1 }, { expiresAtMs: Date.now() + 120000 }, { publicReleaseTarget: "c".repeat(64) }, { version: "2.14.7" }]) {
    invoke.mockResolvedValueOnce({ ...base, ...changed });
    const attempts = commands("start").length;
    await expect(startRelease(binding, review, selected, false, [])).rejects.toThrow();
    expect(commands("start")).toHaveLength(attempts + 1);
  }
});

it("discards prior consent when the original subscription is restored within one render", async () => {
  await open();
  await load();
  await disclose();
  const stale = screen.getByTestId("confirm-dialog-confirm");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "other" });
    fleet.setState({ subscriptionId });
  });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.click(stale);
  expect(absent("sftp-release-consent")).toBeNull();
  expect(commands("start")).toHaveLength(0);
});

it.each(["reused", "substituted expiry", "changed poll", "matching"])(
  "checks the SFTP release history after a %s start receipt", async (scenario) => {
    await open();
    await load();
    await disclose();
    const operationId = scenario === "reused" ? "56c313b9-99ba-4266-80ad-421c341c8cee" : op;
    let startedAtMs = 0;
    let reads = 0;
    invoke.mockImplementation(async (cmd, args) => {
      const command = args?.request?.command;
      if (cmd !== "orchestration_remote_session") return invokeOrchestration(cmd, args);
      if (command.type === "start") {
        startedAtMs = Date.now();
        return { ...binding, status: "started", operationId, review, publicReleaseTarget: target.targetRef,
          expiresAtMs: startedAtMs + 45000 };
      }
      if (command.type === "history" && startedAtMs) {
        reads++;
        const altered = scenario === "substituted expiry" || (scenario === "changed poll" && reads > 1);
        return { ...binding, status: "history", items: [{ operationId, dispatchId: binding.dispatchId,
          state: "unconfirmed", startedAtMs, updatedAtMs: startedAtMs, expiresAtMs: startedAtMs + (altered ? 44000 : 45000) }] };
      }
      return invokeOrchestration(cmd, args);
    });
    await act(async () => { accept(); });
    expect(commands("start")).toHaveLength(1);
    expect(absent("db-selection")).toBeNull();
    if (scenario === "matching") {
      expect(id("db-history")).toHaveTextContent(op);
      expect(absent("db-notice")).toBeNull();
      return;
    }
    expect(id("db-notice")).toHaveTextContent("without reconnecting");
    expect(id("db-list")).toBeDisabled();
    expect(id("db-history")).toBeEmptyDOMElement();
    expect(reads).toBe(scenario === "reused" ? 0 : scenario === "changed poll" ? 2 : 1);
  },
);

it("waits for a manual refresh when the release approval receives an existing operation number", async () => {
  await open("1&sftpStart=stale");
  await load();
  await disclose();
  const reads = commands("history").length;
  await act(async () => { accept(); });
  expect(id("db-notice")).toHaveTextContent("without reconnecting");
  expect(id("db-history")).toBeEmptyDOMElement();
  expect(commands("history")).toHaveLength(reads);
  await act(async () => { click("db-refresh"); });
  expect(id("db-history")).toHaveTextContent("remote outcome is unknown");
  expect(commands("start")).toHaveLength(1);
});
