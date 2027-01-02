import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { backupHarness, deferred } from "../../../test/backupHarness";
import { setLocale } from "../../../lib/i18n";
import { storage, type StorageStatus } from "../../../lib/storage";
import type { SecurityAction } from "../../../lib/storageSecurity";
import { useVaultStore } from "../../../stores/vaultStore";
import { storageStub } from "../../../stubs/storageStub";
import { invokeVault, saveStubVault, VAULT_STORAGE_KEY } from "../../../stubs/commands/vault";
import { StoragePanel } from "./StoragePanel";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), confirm: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/plugin-shell", () => ({ open: vi.fn() }));
vi.mock("../../../lib/appDialogs", () => ({ confirmAppDialog: mocks.confirm, promptAppDialog: vi.fn() }));
vi.mock("../AppProxyPanel", () => ({ AppProxyPanel: () => <p>Proxy editor</p> }));

const password = "test-vault-only";
const passphrase = "browser-only-backup";
const get = (key: string) => screen.getByTestId("storage-" + key);
const find = (key: string) => screen.findByTestId("storage-" + key);
const has = (key: string) => !!screen.queryByTestId("storage-" + key);
const fill = (key: string, value: string) => fireEvent.change(get("security-" + key), { target: { value } });
const status = () => storageStub("storage_status", {}) as StorageStatus;
let connection: string;
let override: ((action: SecurityAction) => Promise<unknown> | undefined) | undefined;

async function click(key: string) {
  await waitFor(() => expect(get(key)).toBeEnabled());
  fireEvent.click(get(key));
}

function actions(op: SecurityAction["op"]) {
  return mocks.invoke.mock.calls.flatMap(([, args]) => {
    const action: SecurityAction | undefined = args?.request?.kind === "security" ? args.request.action : undefined;
    return action?.op === op ? [action] : [];
  });
}

async function open(folder = false) {
  render(<StoragePanel />);
  await find("security-open");
  fireEvent.change(get("connection"), { target: { value: connection } });
  await click("security-open");
  if (folder) {
    await click("browse");
    await click("folder");
    await find("up");
  }
}

async function submit(fields: Record<string, string> = {}) {
  await find("security-dialog");
  for (const [key, value] of Object.entries(fields)) fill(key, value);
  fill("password", password);
  await click("security-submit");
  await waitFor(() => expect(has("security-dialog")).toBe(false));
}

async function create() {
  await open();
  await click("security-discover");
  await click("security-prepare");
  await submit({ name: "Preview A" });
  await click("recovery-show");
  const code = (get("recovery-code") as HTMLInputElement).value;
  await click("recovery-saved");
  await click("security-create");
  await submit();
  await find("security-catalog");
  return code;
}

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.confirm.mockResolvedValue(true);
  const harness = backupHarness();
  harness.reset();
  setLocale("en");
  saveStubVault({ state: "unlocked", entries: [], masterPassword: password });
  useVaultStore.setState({ state: "unlocked", transitionPending: false, requiresUnlock: false, securityEpoch: 0 });
  for (const { id } of status().datasets ?? []) {
    storageStub("storage_run", { request: { kind: "dataset", action: { op: "leave", id } } });
  }
  for (const { id } of status().spaces) {
    storageStub("storage_run", { request: { kind: "space", id, action: { kind: "leave" } } });
  }
  storageStub("storage_connect", { restart: true });
  connection = status().connections.at(-1)!.id;
  override = undefined;
  mocks.invoke.mockImplementation(async (cmd, args) => {
    if (cmd.startsWith("vault_")) return invokeVault(cmd, args);
    if (args?.request?.kind === "security") {
      const result = override?.(args.request.action);
      if (result) return result;
    }
    return cmd.startsWith("storage_") ? storageStub(cmd, args) : harness.invoke(cmd, args);
  });
});

afterEach(() => {
  cleanup();
  localStorage.removeItem(VAULT_STORAGE_KEY);
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("sets up the vault only on demand, cancels without creating and resumes the original draft after a network failure", async () => {
  saveStubVault({ state: "empty", entries: [] });
  await open();
  fireEvent.click(await screen.findByTestId("vault-setup-cancel"));
  expect(actions("discover")).toHaveLength(0);
  await click("security-open");
  for (const key of ["pw1", "pw2"]) {
    fireEvent.change(await screen.findByTestId("vault-setup-" + key), { target: { value: password } });
  }
  fireEvent.click(screen.getByTestId("vault-setup-confirm"));
  await click("security-discover");
  await click("security-prepare");
  expect(get("security-submit")).toBeDisabled();
  await submit({ name: "Preview A" });
  expect(get("recovery-code")).toHaveAttribute("type", "password");
  expect(get("recovery-code")).toHaveValue("••••••••");
  expect(get("security-create")).toBeDisabled();
  expect(actions("create")).toHaveLength(0);
  await click("recovery-show");
  const code = (get("recovery-code") as HTMLInputElement).value;
  await click("recovery-saved");
  await click("security-create");
  override = (a) => a.op === "create" ? Promise.reject("NETWORK") : undefined;
  fill("password", password);
  await click("security-submit");
  await screen.findByText("Cannot reach Feishu right now.");
  expect(get("security-password")).toHaveValue("");
  await click("security-cancel");
  override = undefined;
  await click("security-discover");
  await click("security-prepare");
  await submit({ name: "Preview A" });
  await click("recovery-show");
  expect(get("recovery-code")).toHaveValue(code);
  await click("recovery-saved");
  await click("security-create");
  await submit();
  await find("security-catalog");
  expect(actions("create")[0]).toEqual(actions("create")[1]);
  expect(status().stores?.filter((item) => item.connection === connection)).toHaveLength(1);
  expect(JSON.stringify(status())).not.toContain(code);
});

it("checks the original parent, prioritizes joining and enables only the selected item before the first review", async () => {
  await open(true);
  await click("security-discover");
  await find("security-store");
  expect(get("security-path")).toHaveTextContent("My Drive / Example");
  expect(actions("discover")).toEqual([{ op: "discover", parent: "sample" }]);
  expect(has("security-prepare")).toBe(false);
  expect(has("security-catalog")).toBe(false);
  await click("security-recover");
  fill("name", "Fixture B");
  fill("code", "wrong");
  fill("password", password);
  await click("security-submit");
  await screen.findByText(/Check the recovery code, storage ID/);
  const request = actions("recover")[0];
  if (request.op !== "recover") throw new Error("Missing recovery request");
  await submit({ name: "Fixture B", code: "browser-store-" + request.id });
  await click("security-catalog");
  await find("security-items");
  expect(screen.getAllByTestId("storage-security-enable")).toHaveLength(3);
  fireEvent.click(screen.getAllByTestId("storage-security-enable")[0]);
  await submit();
  await find("dataset-review-dialog");
  expect(status().datasets?.filter((item) => item.connection === connection)).toMatchObject([{ kind: "notes" }]);
  expect(status().spaces.some((s) => s.connection === connection)).toBe(false);
  expect(get("security-detach")).toBeDisabled();
  await click("dataset-later");
  expect(get("sync-notes")).toHaveTextContent("Complete a manual review");
  expect(actions("prepare")).toHaveLength(0);
});

it("keeps legacy reveal scoped and hidden, rejects wrong passwords and discards late replies after blur or lock", async () => {
  for (const dataset of ["notes", "totp"] as const) {
    await storage.pair({ op: "bind", dataset, create: true, folder: "legacy-" + dataset, code: "test", connection, password });
  }
  await storage.bind(connection, "legacy-files", "test", "encrypted");
  await open();
  for (const scope of ["notes", "totp", "files"]) {
    await click("reveal-" + scope);
    expect(get("security-dialog")).toHaveTextContent("legacy-" + scope);
    fill("password", "incorrect");
    await click("security-submit");
    await screen.findByText("Incorrect master password.");
    expect(has("recovery-code")).toBe(false);
    await submit();
    expect(get("recovery-code")).not.toHaveValue("browser-fixture");
    await click("recovery-show");
    expect(get("recovery-code")).toHaveValue("browser-fixture");
    expect(actions("reveal").at(-1)).toMatchObject({ scope });
    fireEvent(window, new Event("blur"));
    expect(has("recovery-dialog")).toBe(false);
  }
  for (const interruption of ["blur", "lock"]) {
    const delayed = deferred<unknown>();
    override = (action) => action.op === "reveal" ? delayed.promise : undefined;
    await click("reveal-notes");
    fill("password", password);
    await click("security-submit");
    expect(get("security-submit")).toHaveAttribute("aria-busy", "true");
    if (interruption === "blur") fireEvent(window, new Event("blur"));
    else act(() => useVaultStore.setState({ state: "locked", securityEpoch: 2 }));
    await act(async () => delayed.resolve({ id: "old", code: "must-never-display", ttl: 30 }));
    expect(has("recovery-dialog")).toBe(false);
    expect(has("security-dialog")).toBe(false);
    expect(document.body.innerHTML).not.toContain("must-never-display");
  }
  expect(get("security-unlock")).toBeEnabled();
});

it("exports only with a distinct passphrase and checks or restores the file after detach", async () => {
  const code = await create();
  await click("reveal-store");
  await submit();
  await click("recovery-show");
  expect(get("recovery-code")).toHaveValue(code);
  await click("recovery-close");
  await click("security-export");
  for (const field of ["password", "passphrase", "repeat"]) fill(field, password);
  await click("security-submit");
  expect(get("security-dialog")).toHaveTextContent("different from the local master password");
  expect(actions("export")).toHaveLength(0);
  await submit({ passphrase, repeat: passphrase });
  expect(get("security-result")).toHaveTextContent("exported and verified");
  await click("security-inspect");
  await submit({ passphrase });
  expect(get("security-result")).toHaveTextContent("File verified");
  await click("security-catalog");
  await click("security-detach");
  expect(get("security-dialog")).toHaveTextContent("Other devices and copies of the keys remain valid");
  await submit();
  expect(has("reveal-store")).toBe(false);
  await click("security-discover");
  await click("security-recover-file");
  await submit({ name: "Fixture C", passphrase });
  expect(get("security-result")).toHaveTextContent("This device has joined");
  expect(actions("recoverFile")).toHaveLength(1);
  expect(JSON.stringify(status())).not.toContain(passphrase);
});

it("verifies history in a read-only migration, skips originals and commits only the reviewed selection", async () => {
  for (const dataset of ["notes", "totp"] as const) {
    const plan = await storage.pair({ op: "bind", dataset, create: true, folder: dataset, code: "legacy", connection, password });
    await storage.review(plan.id, { proof: plan.review.proof, choices: {} });
    await storage.syncNow(plan.id);
  }
  const encrypted = await storage.bind(connection, "encrypted folder", "legacy", "encrypted");
  await storage.file(encrypted.id, { kind: "import", path: "fixture.txt", parents: [], object: null });
  const original = await storage.bind(connection, "public folder", "legacy", "original");
  const before = await Promise.all(status().datasets!.map(({ id }) => storage.timeline(id)));
  await create();
  await click("security-catalog");
  await find("security-items");
  const options = screen.getAllByTestId("storage-security-include");
  expect(options).toHaveLength(4);
  const originals = options.filter((input) => (input as HTMLInputElement).disabled);
  expect(originals).toHaveLength(1);
  expect(originals[0].closest("label")).toHaveTextContent("Originals remain readable");
  options.filter((input) => input !== originals[0]).forEach((input) => fireEvent.click(input));
  await click("security-migrate");
  await submit();
  expect(get("security-plan")).toHaveTextContent("Selected items · 3 · Verified versions · 5");
  expect(status().datasets?.every((item) => !item.managed)).toBe(true);
  fireEvent.click(options[0]);
  expect(has("security-confirm-migration")).toBe(false);
  fireEvent.click(options[0]);
  await click("security-migrate");
  await submit();
  await click("security-confirm-migration");
  await submit();
  const migration = actions("migrate");
  expect(migration).toHaveLength(3);
  expect(migration[1]).toMatchObject({ proof: null });
  expect(migration[2]).toMatchObject({ proof: expect.any(String) });
  expect(get("security-migrated")).toHaveTextContent("original data and history");
  const store = status().stores!.find((entry) => entry.connection === connection)!;
  expect(status().datasets?.every((item) => item.managed === store.id)).toBe(true);
  expect(status().spaces.find((item) => item.id === encrypted.id)?.managed).toBe(store.id);
  expect(status().spaces.find((item) => item.id === original.id)?.managed).toBeUndefined();
  expect(await Promise.all(status().datasets!.map(({ id }) => storage.timeline(id)))).toEqual(before);
  expect(get("security-detach")).toBeDisabled();
});

it("adds individual managed spaces without a second recovery code and requires first review before automatic sync", async () => {
  await create();
  await click("security-catalog");
  for (const scope of ["notes", "totp", "files"]) {
    await click("security-add-" + scope);
    await submit();
    expect(has("recovery-dialog")).toBe(false);
    if (scope !== "files") {
      await find("dataset-review-dialog");
      expect(status().datasets?.find((entry) => entry.kind === scope)?.confirmed).toBeFalsy();
      await click("dataset-apply");
      await waitFor(() => expect(get("dataset-summary")).toHaveTextContent("Sync completed"));
      await click("dataset-later");
      expect(status().datasets?.find((entry) => entry.kind === scope)?.confirmed).toBe(true);
    }
  }
  const store = status().stores!.find((entry) => entry.connection === connection)!;
  expect(status().spaces[0]).toMatchObject({ protection: "encrypted", managed: store.id });
  expect(get("space")).toHaveValue(status().spaces[0].id);
  expect(actions("prepare")).toHaveLength(1);
  expect(actions("add")).toHaveLength(3);
  expect(screen.getAllByTestId("storage-security-item")).toHaveLength(3);
  expect(get("security-detach")).toBeDisabled();
});

it("discards a delayed reveal after changing accounts and excludes transport details from the view", async () => {
  storageStub("storage_connect", { restart: true });
  await create();
  override = (action) => action.op === "reveal" ? Promise.reject("untrusted: fixture-credential") : undefined;
  await click("reveal-store");
  fill("password", password);
  await click("security-submit");
  await screen.findByText(/Check the connection and retry/);
  expect(document.body.innerHTML).not.toContain("fixture-credential");
  await click("security-cancel");
  const delayed = deferred<unknown>();
  override = (action) => action.op === "reveal" ? delayed.promise : undefined;
  await click("reveal-store");
  fill("password", password);
  await click("security-submit");
  const id = status().stores!.find((entry) => entry.connection === connection)!.id;
  const alternate = status().connections.find((entry) => entry.id !== connection);
  if (!alternate) throw new Error("No alternate account");
  fireEvent.change(get("connection"), { target: { value: alternate.id } });
  await act(async () => delayed.resolve({ id, code: "foreign-code", ttl: 30 }));
  expect(get("connection")).toHaveValue(alternate.id);
  expect(has("security-dialog")).toBe(false);
  expect(has("recovery-dialog")).toBe(false);
  expect(document.body.innerHTML).not.toContain("foreign-code");
});

it("keeps offline retrieval local and preserves non-secret file verification results across a native picker blur", async () => {
  const original = await create();
  await click("security-open");
  const previous = status();
  vi.spyOn(storage, "status").mockResolvedValue({
    ...previous, connections: [{ id: connection, account: "", label: "Feishu", registered: false, detached: true }],
  });
  cleanup();
  render(<StoragePanel />);
  await click("security-open");
  await click("reveal-store");
  await submit();
  await click("recovery-show");
  expect(get("recovery-code")).toHaveValue(original);
  await click("recovery-close");
  expect(has("security-discover")).toBe(false);
  const pending = deferred<unknown>();
  override = (action) => action.op === "inspectFile" ? pending.promise : undefined;
  await click("security-inspect");
  fill("passphrase", passphrase);
  fill("password", password);
  await click("security-submit");
  fireEvent(window, new Event("blur"));
  expect(get("security-password")).toHaveValue("");
  expect(get("security-passphrase")).toHaveValue("");
  await act(async () => pending.resolve({ id: "checked-offline", generation: 2 }));
  expect(get("security-result")).toHaveTextContent("File verified · checked-offline · Key generation · 2");
  expect(actions("discover")).toHaveLength(1);
});

it("directs expired native authorization back to local master verification without requesting new Drive credentials", async () => {
  await storage.bind(connection, "legacy-files", "fixture", "encrypted");
  await open();
  await click("reveal-files");
  override = (action) => action.op === "reveal" ? Promise.reject("AUTH_EXPIRED") : undefined;
  fill("password", password);
  await click("security-submit");
  await waitFor(() => expect(get("security-submit")).not.toHaveAttribute("aria-busy"));
  expect(get("security-dialog")).toHaveTextContent("Local verification expired");
  expect(get("security-dialog")).not.toHaveTextContent("Reauthorize");
  expect(get("security-password")).toHaveValue("");
  expect(has("recovery-code")).toBe(false);
  override = undefined;
  await submit();
  await find("recovery-dialog");
});

it("creates two managed file spaces from the project wizard without touching independent Notes or TOTP", async () => {
  for (const dataset of ["notes", "totp"] as const) {
    const plan = await storage.pair({ op: "bind", dataset, create: true, folder: dataset, code: "legacy", connection, password });
    await storage.review(plan.id, { proof: plan.review.proof, choices: {} });
    await storage.automatic(plan.id, dataset === "notes");
  }
  const before = status().datasets!;
  const history = await Promise.all(before.map(({ id }) => storage.timeline(id)));
  render(<StoragePanel />);
  fireEvent.change(await find("connection"), { target: { value: connection } });
  for (const count of [1, 2]) {
    await click("create");
    expect(get("next")).toBeDisabled();
    expect(get("managed")).not.toBeChecked();
    await click("managed");
    await click("next");
    expect(has("space-mode")).toBe(false);
    await click("security-discover");
    if (count === 1) {
      await click("security-prepare");
      await submit({ name: "Test desktop" });
      await click("recovery-saved");
      await click("security-create");
      await submit();
    }
    await click("security-catalog");
    expect(has("security-include")).toBe(false);
    expect(has("security-add-notes")).toBe(false);
    await click("security-add-files");
    await submit();
    await find("save-as");
    expect(status().spaces).toHaveLength(count);
    expect(status().datasets).toEqual(before);
    expect(actions("prepare")).toHaveLength(1);
    expect(actions("migrate")).toHaveLength(0);
    expect(has("recovery-dialog")).toBe(false);
  }
  const store = status().spaces[0].managed;
  expect(store).toBeTruthy();
  expect(status().spaces[1]).toMatchObject({ protection: "encrypted", managed: store });
  expect(await Promise.all(before.map(({ id }) => storage.timeline(id)))).toEqual(history);
  fireEvent.click(screen.getAllByTestId("storage-reveal-files")[1]);
  await submit();
  expect(actions("reveal").at(-1)).toMatchObject({ scope: "store", id: store });
  await click("recovery-close");
  await click("reveal-notes");
  await submit();
  expect(actions("reveal").at(-1)).toMatchObject({ scope: "notes", id: before[0].id });
});
