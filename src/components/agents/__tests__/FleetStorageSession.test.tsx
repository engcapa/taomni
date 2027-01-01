import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseCapabilities, objectFieldsAction, objectListAction, objectSizeAction, objectVerifyAction, readDatabaseCatalog } from "../../../lib/orchestration/databaseSession";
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
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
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

function useListing() {
  window.history.replaceState({}, "", "/?fleetFixture=storage-session&prefixList=1");
}

it("reviews a dedicated prefix and exact page limits, cancelling without opening a connection", async () => {
  useListing();
  await open();
  expect(id("db-session")).toHaveTextContent("List storage objects");
  expect(id("db-history")).toHaveTextContent("service denied this listing");
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", "e".repeat(64));
  expect(id("db-selection")).toHaveTextContent("objects.invalid:9000");
  expect(id("db-selection")).toHaveTextContent("reports/public/");
  expect(id("db-selection")).not.toHaveTextContent("undefined");
  expect(id("storage-list-limits")).toHaveTextContent("Up to 10 names across 2 pages");
  fireEvent.click(id("db-route-direct"));
  id("db-review").focus();
  fireEvent.click(id("db-review"));
  const confirm = await screen.findByTestId("confirm-dialog-message");
  expect(confirm).toHaveTextContent("up to 10 names across 2 pages");
  expect(confirm).toHaveTextContent("reports/public/");
  expect(confirm).toHaveTextContent("CA SHA-256 " + "a".repeat(64));
  expect(confirm).toHaveTextContent("No object content or page tokens");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.keyDown(screen.getByTestId("confirm-dialog-cancel"), { key: "Escape" }); });
  expect(id("db-review")).toHaveFocus();
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(operations().some((c) => c.type === "start")).toBe(false);
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { accept(); });
  expect(operations().filter((c) => c.type === "review")).toEqual(Array(2).fill({
    type: "review", targetRef: "e".repeat(64), route: { mode: "direct" },
  }));
  expect(operations().filter((c) => c.type === "start")).toEqual([{
    type: "start", review: "ab77d7a4-3bde-4a96-877f-24daee60eaef", confirmed: true,
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("fleet-storage-list-limits")).toBeNull();
  expect(invoke.mock.calls.some(([cmd]) => /^(storage_|orchestration_(database|remote)_session)/.test(cmd))).toBe(false);
  expect(JSON.stringify(fleet.getState())).not.toContain("public/");
});

it("drops the listing consent and prefix immediately on a Vault transition", async () => {
  useListing();
  setLocale("zh-CN");
  await open();
  expect(id("db-session")).toHaveTextContent("列举存储对象");
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", "e".repeat(64));
  expect(id("storage-list-limits")).toHaveTextContent("最多 10 个名称，最多读取 2 页");
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("不会共享对象内容或续页令牌");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-storage-list-limits")).toBeNull();
  expect(operations().some((c) => c.type === "start")).toBe(false);
});

it("requires its own plan and approval before any prefix listing", async () => {
  useListing();
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Inspect the public listing");
  fireEvent.click(id("request-object-list"));
  expect(id("request-object-size")).toBeDisabled();
  expect(id("request-object-verify")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(objectListAction);
  expect(id("new-run-modal")).toHaveTextContent("File names may disclose private information");
  fireEvent.click(id("new-run-submit"));
  const decision = await screen.findByTestId("fleet-approve-object-list");
  expect(id("plan-approve")).toBeDisabled();
  expect(screen.queryByTestId("fleet-approve-object-size")).toBeNull();
  fireEvent.click(decision);
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", objectListAction]));
});

it("binds the listing to a main writer with its own setting and exclusive operation", () => {
  const plan = { objective: "list", projectId: "p", baseRef: "main", leadAgent: "Codex", remoteCheck: objectListAction } as const;
  const context = (windowLabel: string, setting: boolean) => ({
    windowLabel, acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "storage.list"], windowLabel, { objectList: setting, objectSize: true }),
  });
  expect(planScope(plan, context("main", true))).toEqual(["worktree:read", objectListAction]);
  expect(planScope(plan, context("peer", true))).toBeNull();
  expect(planScope(plan, context("main", false))).toBeNull();
  for (const patch of [{ requestModel: true }, { requestMysql: true }, { allowWrite: true }, { requestFileStat: true },
    { workspaceAction: "workspace.test" as const }, { redisProjection: "boolean" as const }]) {
    expect(planScope({ ...plan, ...patch }, context("main", true))).toBeNull();
  }
});

it("rejects mixed scopes, cursor injection, unsafe prefixes and any change to the reviewed listing", async () => {
  useListing();
  const route = { mode: "settings" } as const;
  const { targets: [target] } = await readStorageCatalog(binding, objectListAction);
  const change = (patch: Record<string, unknown>) => ({ ...target, object: { ...target.object, ...patch } });
  const catalog = { ...binding, route, status: "catalog" };
  for (const patch of [
    { prefix: "/" }, { prefix: "a//" }, { prefix: "a/../" }, { prefix: ".env/" }, { prefix: "a/.foo/" },
    { prefix: "a/id_rsa/" }, { prefix: "id.key/" }, { prefix: "x/".repeat(193) },
    { list: { maxKeys: 10, maxPages: 1 } }, { list: { maxKeys: 0, maxPages: 1 } },
    { list: { maxKeys: 32, maxPages: 5 } }, { list: { maxKeys: "2", maxPages: 1 } },
    { list: { maxKeys: 2, maxPages: 1, marker: "x" } }, { key: "public/a" }, { verify: { bytes: 0 } },
    { marker: "private" }, { list: null },
  ]) {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [change(patch)] });
    await expect(readStorageCatalog(binding, objectListAction)).rejects.toThrow();
  }
  for (const other of [objectVerifyAction, objectSizeAction] as const) {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [target] });
    await expect(readStorageCatalog(binding, other)).rejects.toThrow();
  }
  for (const patch of [{ prefix: "other/" }, { list: { maxKeys: 11, maxPages: 2 } }, { list: { maxKeys: 10, maxPages: 3 } }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", target: change(patch), route,
      review: "ab77d7a4-3bde-4a96-877f-24daee60eaef", expiresAtMs: Date.now() + 30000 });
    await expect(reviewStorage(binding, target, route, objectListAction)).rejects.toThrow();
  }
});

function useFields() {
  window.history.replaceState({}, "", "/?fleetFixture=storage-session&objectFields=1");
}

async function loadFields() {
  useFields();
  await open();
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", "b".repeat(64));
}

it("confirms only the named values of the selected JSON object and keeps the draft private on cancellation", async () => {
  await loadFields();
  expect(id("db-session")).toHaveTextContent("Read JSON fields");
  expect(id("db-session")).toHaveTextContent("Even a number can be sensitive");
  expect(id("storage-fields")).toHaveTextContent("available_units · integer ready · boolean");
  expect(id("storage-object")).toHaveTextContent("116 bytes");
  fireEvent.click(id("db-route-direct"));
  id("db-review").focus();
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const part of ["available_units · integer", "ready · boolean", "reports/approved/Q1.json",
    "a".repeat(64), "116 bytes", "within 90 seconds", "All other fields stay private"]) {
    expect(message).toHaveTextContent(part);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.keyDown(screen.getByTestId("confirm-dialog-cancel"), { key: "Escape" }); });
  expect(id("db-review")).toHaveFocus();
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(operations().some((cmd) => cmd.type === "start")).toBe(false);
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { accept(); });
  expect(operations().filter((cmd) => cmd.type === "review")).toEqual(Array(2).fill({
    type: "review", targetRef: "b".repeat(64), route: { mode: "direct" },
  }));
  expect(operations().filter((cmd) => cmd.type === "start")).toEqual([{
    type: "start", review: "ab77d7a4-3bde-4a96-877f-24daee60eaef", confirmed: true,
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("fleet-storage-fields")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("available_units");
  expect(invoke.mock.calls.some(([cmd]) => /^(storage_|orchestration_(database|remote)_session)/.test(cmd))).toBe(false);
});

it("clears the selected names and consent if the Vault starts locking in the original window", async () => {
  setLocale("zh-CN");
  await loadFields();
  expect(id("db-session")).toHaveTextContent("读取 JSON 字段");
  expect(id("storage-fields")).toHaveTextContent("available_units · 整数 ready · 布尔值");
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("其他字段不会共享");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-storage-fields")).toBeNull();
  expect(screen.queryByTestId("fleet-storage-object")).toBeNull();
  expect(operations().some((cmd) => cmd.type === "start")).toBe(false);
});

it("requires the explicit JSON scope and personal approval in a separate read-only plan", async () => {
  useFields();
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Read reviewed test counts");
  expect(screen.queryByTestId("fleet-request-model")).toBeNull();
  act(() => fleet.setState((state) => ({
    capabilities: [...new Set([...state.capabilities, "run.tools", "model.review", "model.responses"])],
  })));
  expect(id("request-model")).toBeEnabled();
  fireEvent.click(id("request-object-fields"));
  for (const name of ["request-object-list", "request-object-size", "request-object-verify", "new-run-scope", "request-model"]) {
    expect(id(name)).toBeDisabled();
  }
  expect(id("plan-scope")).toHaveTextContent(objectFieldsAction);
  expect(id("new-run-modal")).toHaveTextContent("every field is safe to share");
  fireEvent.click(id("new-run-submit"));
  const decision = await screen.findByTestId("fleet-approve-object-fields");
  expect(id("plan-approve")).toBeDisabled();
  expect(screen.queryByTestId("fleet-approve-object-verify")).toBeNull();
  fireEvent.click(decision);
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", objectFieldsAction]));
});

it("fails closed on a mixed plan, a foreign window or a missing data permission", () => {
  const plan = { objective: "peek", projectId: "p", baseRef: "main", leadAgent: "Codex", remoteCheck: objectFieldsAction } as const;
  const context = (windowLabel: string, enabled: boolean) => ({
    windowLabel, acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "storage.fields"], windowLabel,
      { objectFields: enabled, objectVerify: true, objectSize: true, objectList: true }),
  });
  expect(planScope(plan, context("main", true))).toEqual(["worktree:read", objectFieldsAction]);
  expect(planScope(plan, context("detached", true))).toBeNull();
  expect(planScope(plan, context("main", false))).toBeNull();
  for (const patch of [{ requestModel: true }, { allowWrite: true }, { requestFileStat: true },
    { requestMysql: true }, { workspaceAction: "workspace.test" as const }, { redisProjection: "boolean" as const }]) {
    expect(planScope({ ...plan, ...patch }, context("main", true))).toBeNull();
  }
});

it("rejects malformed, sensitive or replaced field selections even at the same object and endpoint", async () => {
  useFields();
  const route = { mode: "settings" } as const;
  const { targets: [target] } = await readStorageCatalog(binding, objectFieldsAction);
  const patched = (patch: Record<string, unknown>) => ({ ...target, object: { ...target.object, ...patch } });
  const catalog = { ...binding, route, status: "catalog" };
  const first = { name: "a", kind: "integer" };
  for (const patch of [
    { fields: null }, { fields: [] }, { fields: [null] }, { fields: [first, first] },
    { fields: [{ name: "z", kind: "integer" }, first] }, { fields: [{ ...first, kind: "text" }] },
    { fields: [{ ...first, other: 42 }] }, { fields: [{ ...first, name: "account_pin" }] },
    { fields: [{ ...first, name: "token" }] }, { fields: [{ ...first, name: "key" }] },
    { fields: [{ ...first, name: "a/b" }] }, { fields: [{ ...first, name: "a".repeat(33) }] },
    { fields: Array.from({ length: 17 }, (_, i) => ({ ...first, name: "a" + String(i).padStart(2, "0") })) },
    { key: "approved/.hidden.json" }, { key: "approved/secrets.json" }, { key: "approved/a.txt" },
    { verify: null }, { verify: { bytes: 0, sha256: "b".repeat(64) } },
    { verify: { bytes: 16385, sha256: "b".repeat(64) } }, { list: { maxPages: 1, maxKeys: 1 } },
  ]) {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [patched(patch)] });
    await expect(readStorageCatalog(binding, objectFieldsAction)).rejects.toThrow();
  }
  for (const other of [objectVerifyAction, objectSizeAction, objectListAction] as const) {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [target] });
    await expect(readStorageCatalog(binding, other)).rejects.toThrow();
  }
  for (const patch of [{ fields: [first] }, { fields: [{ name: "ready", kind: "integer" }] },
    { key: "approved/other.json" }, { verify: { bytes: 116, sha256: "c".repeat(64) } }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", target: patched(patch), route,
      review: "ab77d7a4-3bde-4a96-877f-24daee60eaef", expiresAtMs: Date.now() + 30000 });
    await expect(reviewStorage(binding, target, route, objectFieldsAction)).rejects.toThrow();
  }
});

function interruptStorage(capability: string) {
  const state = fleet.getState();
  expect(state.capabilities).toContain(capability);
  act(() => {
    fleet.setState({ capabilities: state.capabilities.filter((value) => value !== capability) });
    fleet.setState(state, true);
  });
}

it.each(["storage.size", "storage.verify", "storage.list", "storage.fields"])(
  "forgets the target and aborts the dialog after briefly losing %s", async (capability) => {
    if (capability === "storage.fields") await loadFields();
    else if (capability === "storage.list") {
      window.history.replaceState({}, "", "/?fleetFixture=storage-session&prefixList=1");
      await open();
      fireEvent.click(id("db-list"));
      await screen.findByTestId("fleet-db-target");
      change("db-target", "e".repeat(64));
    } else await load(capability === "storage.verify");
    expect(id("storage-object")).toBeVisible();
    fireEvent.click(id("db-review"));
    await screen.findByTestId("confirm-dialog-message");
    interruptStorage(capability);
    expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
    expect(screen.queryByTestId("fleet-storage-object")).toBeNull();
    expect(operations().some((op) => op.type === "start")).toBe(false);
    await waitFor(() => expect(id("db-list")).toBeEnabled());
    expect(screen.queryByTestId("fleet-db-target")).toBeNull();
  },
);

it("requires a new storage choice after transient withdrawal during planning and approval", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Read the approved release size");
  fireEvent.click(id("request-object-size"));
  interruptStorage("storage.size");
  expect(id("new-run-submit")).toBeDisabled();
  expect(id("new-run-modal")).toHaveTextContent("Remote access changed");
  fireEvent.click(id("request-object-size"));
  fireEvent.click(id("request-object-size"));
  fireEvent.click(id("new-run-submit"));
  fireEvent.click(await screen.findByTestId("fleet-approve-object-size"));
  expect(id("plan-approve")).toBeEnabled();
  interruptStorage("run.approve");
  expect(id("approve-object-size")).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(id("approve-object-size"));
  const trigger = screen.getByTestId("agents-dispatch-open");
  trigger.focus();
  fireEvent.click(trigger);
  const input = await screen.findByTestId("fleet-new-run-objective");
  await waitFor(() => expect(input).toHaveFocus());
  fireEvent.keyDown(input, { key: "Escape" });
  await waitFor(() => expect(screen.queryByTestId("fleet-new-run-modal")).toBeNull());
  await waitFor(() => expect(trigger).toHaveFocus());
  expect(id("approve-object-size")).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  expect(id("plan-cancel")).toBeEnabled();
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "run.approve")).toBe(false);
});

it("never accepts the previous storage plan receipt for a new plan", async () => {
  await fleet.getState().refresh();
  const before = fleet.getState();
  invoke.mockImplementation(async (command, args) => {
    const response = await invokeOrchestration<Record<string, unknown>>(command, args);
    return args?.request?.command === "run.plan" ? { ...response, requestId: "retired" } : response;
  });
  expect(await before.createRunWithTasks({
    objective: "Read only byte count", projectId: "repo", baseRef: "main", leadAgent: "Codex", remoteCheck: objectSizeAction,
  })).toBe(false);
  expect(fleet.getState().selectedTaskId).toBe(before.selectedTaskId);
  expect(invoke.mock.calls.filter(([,args]) => args?.request?.command === "run.plan")).toHaveLength(1);
});
