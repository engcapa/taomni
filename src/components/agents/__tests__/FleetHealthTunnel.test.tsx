import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseCapabilities, databaseTask, healthAction } from "../../../lib/orchestration/databaseSession";
import {
  discoverHealth, healthStatus, readHealth, reviewHealth, startHealth, stopHealth, type HealthLease,
} from "../../../lib/orchestration/healthTunnel";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { publicHealthTarget } from "../../../stubs/commands/orchestrationHealth";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = location.href;
const locale = getLocale();
const target = publicHealthTarget();
const op = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const ticket = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const scope = { generation: "g", taskId: "T-141", dispatchId: "disp-141" };
const binding = { ...scope, subscriber: "owner" };
const id = (name: string) => screen.getByTestId("fleet-" + name);
const ready = (name: string) => screen.findByTestId("fleet-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-" + name)).toBeNull();
const click = (name: string) => fireEvent.click(id(name));
const edit = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const actions = (name: string) => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_remote_session" && args?.request?.command?.action?.type === "tunnel." + name ? [args.request.command.action] : []);
const accept = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vault.setState(vault.getInitialState(), true);
});

async function open(mode = "review") {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&publicHealth=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await ready("task-item-T-141"));
  expect(await ready("health-panel")).toHaveTextContent("GET /ready");
}

async function prepare(mode = "review") {
  await open(mode);
  fireEvent.click(await ready("health-list"));
  expect(await ready("health-target")).toHaveFocus();
  edit("health-target", target.targetRef);
  expect(id("health-identity")).toHaveTextContent("taomni_preview@preview.invalid:2222");
  expect(id("health-start")).toBeDisabled();
  click("health-agree");
  click("health-route-direct");
  expect(id("health-agree")).not.toBeChecked();
  click("health-agree");
  click("health-start");
  return screen.findByTestId("confirm-dialog-message");
}

it("only authorizes the dedicated public readiness plan, without authenticating or opening a connection", async () => {
  await open();
  const caps = databaseCapabilities(["run.plan", "ssh.revision"], "main", { sshHealth: true });
  expect(caps).toEqual(["run.plan", "ssh.health"]);
  expect(databaseCapabilities(caps, "detached", { sshHealth: true })).toEqual(["run.plan"]);
  const task = fleet.getState().tasks.find((item) => item.id === scope.taskId)!;
  expect(databaseTask(task, caps)).toBe(true);
  expect(databaseTask({ ...task, requestedScope: ["worktree:read", "terminal.run"] }, caps)).toBe(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await ready("new-run-modal");
  edit("new-run-project", "repo");
  edit("new-run-objective", "Public readiness");
  click("request-ssh-health");
  expect(id("request-ssh-revision")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(healthAction);
  click("new-run-submit");
  const approval = await ready("approve-ssh-health");
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(approval);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")
    ?.[1].request.params.approvedScope).toEqual(["worktree:read", healthAction]));
  expect(actions("start")).toHaveLength(0);
});

it("keeps changed host approval independent, restores focus on dismissal and never starts the cancelled tunnel", async () => {
  const dialog = await prepare("host");
  expect(dialog).toHaveTextContent(target.ssh.hostKeySha256);
  accept();
  await waitFor(() => expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("30-second tunnel"));
  expect(actions("start")).toHaveLength(0);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("health-start")).toHaveFocus());
  expect(id("health-notice")).toHaveTextContent("cancelled");
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command?.type === "dismiss")).toBe(true);
  expect(actions("start")).toHaveLength(0);
});

it("does not retry an unconfirmed start and requires a new status and approval", async () => {
  const dialog = await prepare();
  for (const text of ["T-141", "disp-141", "127.0.0.1:48117", target.ssh.hostKeySha256, target.targetRef]) {
    expect(dialog).toHaveTextContent(text);
  }
  accept();
  await waitFor(() => expect(id("health-notice")).toHaveTextContent("No automatic retry"));
  expect(actions("start")).toHaveLength(1);
  expect(actions("start")[0]).toMatchObject({ targetRef: target.targetRef, review: ticket,
    service: target.ssh.health, bindAddr: "127.0.0.1", confirmed: true, hostChanged: false });
  expect(actions("read")).toHaveLength(0);
  absent("health-start");
  absent("health-list");
  click("health-refresh");
  await ready("health-list");
  expect(actions("start")).toHaveLength(1);
});

it.each(["vault", "subscriber", "dispatch"])("abandons the pending authorization on %s loss", async (reason) => {
  await prepare();
  const old = screen.getByTestId("confirm-dialog-confirm");
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 5 });
    if (reason === "subscriber") fleet.setState({ subscriptionId: null });
    if (reason === "dispatch") fleet.setState({ tasks: fleet.getState().tasks.map((t) => t.id === scope.taskId
      ? { ...t, activeDispatchId: "different" } : t) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(old);
  expect(actions("start")).toHaveLength(0);
});

it("requires an exact listening state, separates the request from opening and keeps stop available on uncertainty", async () => {
  await open("listening");
  expect(await ready("health-bound")).toHaveTextContent("127.0.0.1:53249");
  expect(actions("read")).toHaveLength(0);
  click("health-read");
  await ready("health-notice");
  expect(actions("read")).toHaveLength(1);
  absent("health-read");
  expect(id("health-stop")).toBeEnabled();
  click("health-stop");
  await waitFor(() => expect(actions("stop")).toHaveLength(1));
  expect(actions("stop")[0].operationId).toBe(actions("read")[0].operationId);
});

it("rejects a wildcard listener before offering a readiness request", async () => {
  await open("mismatch");
  await ready("health-notice");
  absent("health-read");
  absent("health-current");
  expect(actions("read")).toHaveLength(0);
});

it("binds each command and reply to the exact original operation, TTL, subscriber and target", async () => {
  const route = { mode: "settings" } as const;
  const expiresAtMs = Date.now() + 28_000;
  const live: HealthLease = { operationId: op, state: "listening", targetRef: target.targetRef, bindAddr: "127.0.0.1", port: 32123, expiresAtMs };
  const result = { ...scope, status: "started", review: ticket, operationId: op, expiresAtMs,
    subscriber: "owner", targetRef: target.targetRef, service: target.ssh.health, bindAddr: "127.0.0.1" };
  invoke.mockResolvedValueOnce({ ...scope, status: "review", review: ticket, route, target,
    hostChanged: false, tunnelOwner: "owner", expiresAtMs });
  const review = await reviewHealth(binding, target, route);
  for (const change of [{ service: { ...target.ssh.health, port: 22 } }, { subscriber: "another" }, { bindAddr: "::1" },
    { targetRef: "0".repeat(64) }, { expiresAtMs: Date.now() + 31_000 }, { operationId: ticket }, { review: op }, { token: "value" }]) {
    invoke.mockResolvedValueOnce({ ...result, ...change });
    await expect(startHealth(binding, review)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(result);
  expect((await startHealth(binding, review)).operationId).toBe(op);
  invoke.mockResolvedValueOnce({ ...scope, status: "requested", subscriber: "owner", operationId: op, port: 32123 });
  await readHealth(binding, live);
  invoke.mockResolvedValueOnce({ ...scope, status: "cancelling", subscriber: "owner", operationId: op });
  await stopHealth(binding, op);
  invoke.mockResolvedValueOnce({ ...scope, status: "requested", subscriber: "owner", operationId: op, port: 32124 });
  await expect(readHealth(binding, live)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...scope, status: "revoked", subscriber: "other", operationId: op });
  await expect(stopHealth(binding, op)).rejects.toThrow();
  for (const change of [{ port: 0 }, { state: "closed" }, { bindAddr: "0.0.0.0" }, { expiresAtMs: 1 }]) {
    const count = invoke.mock.calls.length;
    await expect(readHealth(binding, { ...live, ...change } as HealthLease)).rejects.toThrow();
    expect(invoke.mock.calls).toHaveLength(count);
  }
  const row = { operationId: op, dispatchId: scope.dispatchId, state: "reading",
    startedAtMs: expiresAtMs - 30_000, updatedAtMs: expiresAtMs - 29_000, expiresAtMs };
  for (const items of [[live, live], [], [{ ...live, operationId: ticket }], [{ ...live, expiresAtMs: expiresAtMs + 1 }]]) {
    invoke.mockResolvedValueOnce({ ...scope, status: "history", items: [row] });
    invoke.mockResolvedValueOnce({ ...scope, status: "tunnels", subscriber: "owner", items });
    await expect(healthStatus(binding)).rejects.toThrow();
  }
});

it("rejects catalog substitutions and cross-scope credentials before authentication", async () => {
  for (const change of [{ environment: "production" }, { classification: "internal" }, { principal: "root" },
    { ssh: { ...target.ssh, expectedRevision: "a".repeat(40) } },
    { ssh: { ...target.ssh, health: { ...target.ssh.health, address: "::1" } } },
    { ssh: { ...target.ssh, health: { ...target.ssh.health, port: 80 } } }, { password: "foreign" }]) {
    invoke.mockResolvedValueOnce({ ...scope, status: "catalog", targets: [{ ...target, ...change }], route: { mode: "settings" } });
    await expect(discoverHealth(binding)).rejects.toThrow();
  }
});

it("discards prior consent when the original subscription is restored within one render", async () => {
  await prepare();
  const stale = screen.getByTestId("confirm-dialog-confirm");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "other" });
    fleet.setState({ subscriptionId });
  });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.click(stale);
  expect(actions("start")).toHaveLength(0);
});
