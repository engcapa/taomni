import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseCapabilities, sshRevisionAction, sftpVerifyAction, readDatabaseCatalog } from "../../../lib/orchestration/databaseSession";
import { readRemoteCatalog, reviewRemote } from "../../../lib/orchestration/remoteSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { remoteTarget } from "../../../stubs/commands/orchestrationDatabase";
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
