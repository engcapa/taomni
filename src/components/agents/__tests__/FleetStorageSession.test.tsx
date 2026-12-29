import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseCapabilities, objectSizeAction, objectVerifyAction, readDatabaseCatalog } from "../../../lib/orchestration/databaseSession";
import { readStorageCatalog, reviewStorage } from "../../../lib/orchestration/storageSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const url = window.location.href;
const locale = getLocale();
const operations = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_storage_session")
  .map(([, args]) => args.request.command);
const accept = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=storage-session");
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

async function open(verify = false) {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(verify ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
}

async function load(verify: boolean) {
  await open(verify);
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", (verify ? "d" : "c").repeat(64));
  expect(id("db-selection")).toHaveTextContent("reports/approved/Q1.json");
  expect(id("storage-object")).toHaveTextContent("reports/approved/");
}

it("keeps an exact size request independent of regular storage connections and prior decisions", async () => {
  await load(false);
  expect(id("db-session")).toHaveTextContent("Storage object size");
  expect(id("db-selection")).toHaveTextContent("reports.s3.us-east-1.amazonaws.com:443");
  expect(id("db-selection")).toHaveTextContent("123456789012");
  expect(id("db-history")).toHaveTextContent("service denied this read");
  fireEvent.click(id("db-route-direct"));
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("only the byte count");
  expect(message).toHaveTextContent("reports/approved/Q1.json");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(operations().some((c) => c.type === "start")).toBe(false);
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { accept(); });
  expect(operations().filter((c) => c.type === "start")).toEqual([{
    type: "start", review: "ab77d7a4-3bde-4a96-877f-24daee60eaef", confirmed: true,
  }]);
  expect(operations().filter((c) => c.type === "review")).toEqual(Array(2).fill({
    type: "review", targetRef: "c".repeat(64), route: { mode: "direct" },
  }));
  expect(id("db-notice")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("fleet-storage-object")).toBeNull();
  expect(invoke.mock.calls.some(([cmd]) => /^(storage_|orchestration_(database|remote)_session)/.test(cmd))).toBe(false);
});

it("reviews the complete Azure Blob comparison and drops the original dialog when Vault locks", async () => {
  await load(true);
  expect(id("db-session")).toHaveTextContent("Verify a storage object");
  expect(id("db-selection")).toHaveTextContent("quarter.blob.core.windows.net");
  expect(id("storage-object")).toHaveTextContent("125 bytes");
  expect(id("db-history")).toHaveTextContent("remote outcome is unknown");
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("f".repeat(64));
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-storage-object")).toBeNull();
  expect(operations().some((c) => c.type === "start")).toBe(false);
  act(() => {
    setLocale("zh-CN");
    vault.setState({ transitionPending: false, securityEpoch: 7 });
  });
  await screen.findByTestId("fleet-db-list");
  expect(id("db-session")).toHaveTextContent("核对存储对象");
  expect(JSON.stringify(fleet.getState())).not.toContain("Q1.json");
});

it.each(["object-size", "object-verify"])("grants a single explicit %s scope without database or model access", async (mode) => {
  await open(false);
  const other = mode === "object-size" ? "object-verify" : "object-size";
  const action = mode === "object-size" ? objectSizeAction : objectVerifyAction;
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

it("rejects a different credential origin, scope, method, route or operation digest", async () => {
  const route = { mode: "settings" } as const;
  const target = { engine: "s3", host: "store.invalid", port: 9000, id: "archive", environment: "test",
    targetRef: "a".repeat(64), object: { provider: "minio", region: "us-east-1", rootSha256: "b".repeat(64),
      bucket: "reports", key: "approved/sample.json", prefix: "approved/", verify: { bytes: 0, sha256: "c".repeat(64) } } };
  const catalog = { ...binding, route, status: "catalog", targets: [target] };
  for (const object of [{ key: "../other" }, { key: "approved/%2e" }, { provider: "aws" }, { bucket: "bad.bucket" },
    { prefix: "another/" }, { rootSha256: "z".repeat(64) }, { verify: { bytes: 16 * 1024 * 1024 + 1, sha256: "a".repeat(64) } },
    { verify: undefined }, { url: "https://foreign.invalid/" }, { secret: "value" }]) {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [{ ...target, object: { ...target.object, ...object } }] });
    await expect(readStorageCatalog(binding, objectVerifyAction)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog);
  await expect(readStorageCatalog(binding, objectSizeAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog);
  await expect(readDatabaseCatalog(binding, objectVerifyAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog);
  const { targets } = await readStorageCatalog(binding, objectVerifyAction);
  for (const changed of [{ taskId: "other" }, { target: { ...target, host: "other.invalid" } },
    { target: { ...target, object: { ...target.object, key: "approved/other" } } },
    { route: { mode: "direct" } }, { expiresAtMs: 1 }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", target, review: "ab77d7a4-3bde-4a96-877f-24daee60eaef",
      expiresAtMs: Date.now() + 45000, route, ...changed });
    await expect(reviewStorage(binding, targets[0], route, objectVerifyAction)).rejects.toThrow();
  }
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "storage.size"], "main", { objectVerify: true }) };
  const plan = { objective: "check", projectId: "p", baseRef: "main", leadAgent: "Codex", remoteCheck: objectVerifyAction } as const;
  expect(planScope(plan, ctx)).toEqual(["worktree:read", objectVerifyAction]);
  expect(planScope({ ...plan, remoteCheck: objectSizeAction }, ctx)).toBeNull();
  for (const patch of [{ requestModel: true }, { requestMysql: true }, { workspaceAction: "workspace.test" as const }, { allowWrite: true }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
});
