import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { backupHarness, deferred } from "../../../test/backupHarness";
import { setLocale } from "../../../lib/i18n";
import { storage, type StorageStatus } from "../../../lib/storage";
import { storageActivity } from "../../../lib/storageSignals";
import { SpaceFiles } from "./SpaceFiles";
import { storageStub } from "../../../stubs/storageStub";
import { StoragePanel } from "./StoragePanel";
import { BackupAuthorizationBanner } from "../backup/BackupAuthorizationBanner";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), confirm: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/plugin-shell", () => ({ open: vi.fn() }));
vi.mock("../../../lib/appDialogs", () => ({ confirmAppDialog: mocks.confirm, promptAppDialog: vi.fn() }));
vi.mock("../AppProxyPanel", () => ({ AppProxyPanel: () => <p>Proxy editor</p> }));

let harness: ReturnType<typeof backupHarness>;
const get = (id: string) => screen.getByTestId("storage-" + id);

async function click(id: string) {
  await waitFor(() => expect(get(id)).toBeEnabled());
  fireEvent.click(get(id));
}

beforeEach(() => {
  vi.clearAllMocks();
  harness = backupHarness();
  harness.reset();
  const previous = storageStub("storage_status", {}) as StorageStatus;
  for (const { id } of previous.datasets ?? []) {
    storageStub("storage_run", { request: { kind: "dataset", action: { op: "leave", id } } });
  }
  for (const { id } of previous.spaces) {
    storageStub("storage_run", { request: { kind: "space", id, action: { kind: "leave" } } });
  }
  setLocale("en");
  mocks.invoke.mockImplementation(async (cmd, args) => cmd.startsWith("storage_")
    ? storageStub(cmd, args) : harness.invoke(cmd, args));
  mocks.confirm.mockResolvedValue(true);
});

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

it("defaults to a protected space, erases cancelled codes and keeps both previous versions after restore", async () => {
  render(<StoragePanel />);
  await click("connect");
  await click("create");
  expect(get("next")).toBeDisabled();
  await click("independent");
  await click("next");
  expect(get("space-mode")).toHaveValue("encrypted");
  fireEvent.change(get("space-mode"), { target: { value: "original" } });
  expect(get("space-dialog")).toHaveTextContent("download every original");
  await click("next");
  await screen.findByTestId("storage-code");
  const first = (get("code") as HTMLInputElement).value;
  expect(get("bind")).toBeDisabled();
  await click("bind-cancel");
  expect(screen.queryByTestId("storage-code")).toBeNull();
  await click("create");
  expect(get("next")).toBeDisabled();
  await click("independent");
  await click("next");
  await click("next");
  await screen.findByTestId("storage-code");
  expect(get("code")).not.toHaveValue(first);
  await click("code-saved");
  await click("bind");
  await screen.findByTestId("storage-save-as");
  await waitFor(() => expect(get("save-as")).toBeEnabled());
  fireEvent.change(get("name"), { target: { value: "reports/预算.pdf" } });
  await click("save-as");
  await click("save-next");
  await click("history");
  await click("restore");
  await waitFor(() => expect(screen.queryByTestId("storage-versions")).toBeNull());
  await click("history");
  const history = within(await screen.findByTestId("storage-versions"));
  expect(history.getAllByTestId("storage-copy")).toHaveLength(3);
  expect(history.getAllByTestId("storage-restore")).toHaveLength(2);
  expect(history.getAllByText(/预算.pdf/)).toHaveLength(3);
  expect(harness.disk.remote.config.targets).toHaveLength(1);
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "backup_settings_patch")).toBe(false);
});

it("restores active progress on remount and cancels by job id", async () => {
  const status = await storage.status();
  const active: StorageStatus["active"] = { id: "current", phase: "downloading", done: 7, total: 10 };
  vi.spyOn(storage, "status").mockResolvedValue({ ...status, active });
  const cancel = vi.spyOn(storage, "cancel").mockResolvedValue(undefined);
  render(<StoragePanel />);
  await screen.findByTestId("storage-cancel");
  expect(get("panel")).toHaveTextContent("7 B / 10 B · 70%");
  expect(get("connect")).toBeDisabled();
  await click("cancel");
  expect(cancel).toHaveBeenCalledWith("current");
});

it("blocks duplicate operations and hides raw transport failure details", async () => {
  const request = deferred<never>();
  const connect = vi.spyOn(storage, "connect").mockImplementation(() => request.promise);
  render(<StoragePanel />);
  await click("connect");
  expect(get("connect")).toBeDisabled();
  fireEvent.click(get("connect"));
  expect(connect).toHaveBeenCalledTimes(1);
  await act(async () => request.reject("transport: sensitive information"));
  expect(get("panel")).not.toHaveTextContent("sensitive information");
  expect(get("panel")).toHaveTextContent("Check the connection");
  expect(get("connect")).toBeEnabled();
});

it("keeps the authorization banner with its original storage or backup owner", async () => {
  await harness.invoke("backup_feishu_authorize", { targetId: "storage" });
  render(<><BackupAuthorizationBanner /><StoragePanel /></>);
  await screen.findByTestId("backup-feishu-session");
  expect(within(get("panel")).getAllByTestId("backup-feishu-session")).toHaveLength(1);
  expect(screen.getAllByTestId("backup-feishu-session")).toHaveLength(1);
  expect(get("connect")).toBeDisabled();
});

it("keeps a failed upload available for local export and preserves the operation ID", async () => {
  const draft = {
    object: "doc", id: "staged", parents: [], path: "my-draft", created: 1, size: 5,
    change: { kind: "save" as const }, writer: "device", deleted: false,
  };
  vi.spyOn(storage, "pending").mockResolvedValue([draft]);
  const action = vi.spyOn(storage, "file").mockRejectedValueOnce("NETWORK").mockResolvedValue(null);
  render(<StoragePanel />);
  await click("connect");
  await click("create");
  expect(get("next")).toBeDisabled();
  await click("independent");
  await click("next");
  await click("next");
  await click("code-saved");
  await click("bind");
  await click("save-as");
  await screen.findByTestId("storage-save-draft");
  expect(get("files")).toHaveTextContent("my-draft");
  expect(get("panel")).toHaveTextContent("Cannot reach Feishu");
  await click("save-draft");
  expect(action).toHaveBeenLastCalledWith(expect.any(String), { kind: "exportPending", operation: "staged" });
  await click("retry");
  expect(action).toHaveBeenLastCalledWith(expect.any(String), { kind: "retry", operation: "staged" });
});

it("recovers a local draft after losing the shared grant without contacting another Drive", async () => {
  const status = await storage.status();
  vi.spyOn(storage, "status").mockResolvedValue({
    ...status, active: null,
    connections: [{ id: "old", registered: false, detached: true, account: "", label: "Feishu" }],
    spaces: [{ id: "space", connection: "old", folder: "root", protection: "encrypted", available: false }],
  });
  const list = vi.spyOn(storage, "list");
  const action = vi.spyOn(storage, "file").mockResolvedValue(null);
  vi.spyOn(storage, "pending").mockResolvedValue([{
    object: "obj", id: "local", parents: [], path: "pending.txt", created: 1, size: 7,
    change: { kind: "save" }, writer: "writer", deleted: false,
  }]);
  render(<StoragePanel />);
  fireEvent.change(await screen.findByTestId("storage-space"), { target: { value: "space" } });
  await screen.findByTestId("storage-save-draft");
  expect(get("retry")).toBeDisabled();
  await click("save-draft");
  expect(action).toHaveBeenCalledWith("space", { kind: "exportPending", operation: "local" });
  expect(list).not.toHaveBeenCalled();
  expect(screen.queryByTestId("storage-save-as")).toBeNull();
});

it("requires a saved recovery code and a local master password before previewing TOTP", async () => {
  render(<StoragePanel />);
  await click("connect");
  await click("migrate-totp");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("next");
  await screen.findByTestId("storage-dataset-code");
  await click("dataset-saved");
  expect(get("dataset-bind")).toBeDisabled();
  expect(get("dataset-password")).toHaveAttribute("type", "password");
  fireEvent.change(get("dataset-password"), { target: { value: "dummy-password" } });
  await click("dataset-bind");
  await screen.findByTestId("storage-dataset-summary");
  expect(get("dataset-review-dialog")).toHaveTextContent("HOTP remaining on this device");
  expect(screen.queryByTestId("storage-dataset-code")).toBeNull();
  await click("dataset-later");
  const approvals = () => mocks.invoke.mock.calls.filter(([, args]) => args?.request?.action?.approval);
  expect(approvals()).toHaveLength(0);
  await click("dataset-review");
  await click("dataset-apply");
  await waitFor(() => expect(get("dataset-summary")).toHaveTextContent("Sync completed"));
  expect(approvals()).toHaveLength(1);
  expect(JSON.stringify(approvals())).not.toContain("dummy-password");
  await click("dataset-later");
  await click("manage-totp");
  await click("dataset-leave");
  await waitFor(() => expect(screen.queryByTestId("storage-dataset-review")).toBeNull());
});

it("keeps a conflict unresolved until a choice is made and rejects a stale approval", async () => {
  render(<StoragePanel />);
  await click("connect");
  await click("migrate-notes");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("next");
  await screen.findByTestId("storage-dataset-saved");
  await click("dataset-saved");
  vi.spyOn(storage, "pair").mockResolvedValueOnce({ id: "notes", review: {
    proof: "review-a", local: 2, uploads: 1, excluded: 0, additions: 0, updates: 1, deletions: 0, removals: 0,
    conflicts: [{ label: "Meeting", field: "body", base: "Friday", options: ["Monday", "Tuesday"], sources: [null, "remote"] }],
  } });
  const submit = vi.spyOn(storage, "review").mockRejectedValueOnce("STALE_REVIEW");
  await click("dataset-bind");
  await screen.findByTestId("storage-dataset-apply");
  expect(get("dataset-apply")).toBeDisabled();
  expect(screen.getAllByTestId("storage-body-diff")[0].querySelector("del")).toHaveTextContent("Fri");
  expect(screen.getAllByTestId("storage-body-diff")[1].querySelector("ins")).toHaveTextContent("Tues");
  fireEvent.click(screen.getAllByRole("radio")[1]);
  await click("dataset-apply");
  expect(submit).toHaveBeenCalledWith("notes", { proof: "review-a", choices: { 0: 1 } });
  await waitFor(() => expect(get("panel")).toHaveTextContent("Data changed after preview"));
  expect(screen.queryByTestId("storage-dataset-review-dialog")).toBeNull();
});

it("does not commit a propagated deletion when its second confirmation is cancelled", async () => {
  render(<StoragePanel />);
  await click("connect");
  await click("migrate-notes");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("next");
  await screen.findByTestId("storage-dataset-saved");
  await click("dataset-saved");
  vi.spyOn(storage, "pair").mockResolvedValueOnce({ id: "notes", review: {
    proof: "review-b", local: 2, uploads: 1, excluded: 0, additions: 0, updates: 0, deletions: 0, removals: 1, conflicts: [],
  } });
  mocks.confirm.mockResolvedValueOnce(false);
  const submit = vi.spyOn(storage, "review");
  await click("dataset-bind");
  await screen.findByTestId("storage-dataset-apply");
  await click("dataset-apply");
  await waitFor(() => expect(mocks.confirm).toHaveBeenCalledWith(expect.objectContaining({ danger: true })));
  expect(submit).not.toHaveBeenCalled();
  expect(await screen.findByTestId("storage-dataset-summary")).toHaveTextContent("Review existing data");
});

it("requires the first approved baseline before opting into background sync", async () => {
  render(<StoragePanel />);
  await click("connect");
  await click("migrate-notes");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("next");
  await click("dataset-saved");
  await click("dataset-bind");
  await screen.findByTestId("storage-dataset-summary");
  expect(screen.queryByTestId("storage-auto")).toBeNull();
  await click("dataset-apply");
  await waitFor(() => expect(get("dataset-summary")).toHaveTextContent("Sync completed"));
  await click("dataset-later");
  expect(get("auto")).toHaveAttribute("aria-checked", "false");
  await click("auto");
  await waitFor(() => expect(get("auto")).toHaveAttribute("aria-checked", "true"));
  await click("auto");
  await waitFor(() => expect(get("auto")).toHaveAttribute("aria-checked", "false"));
});

it("keeps the displayed list offline and waits for the active operation before fetching new heads", async () => {
  const space = { available: true, id: "s", protection: "encrypted", connection: "f", folder: "dir" } as const;
  const health = { heads: [] as string[], conflicts: 0, pending: 0, error: null };
  const run = async (work: () => Promise<void>) => work();
  vi.spyOn(storage, "downloads").mockResolvedValue([]);
  const list = vi.spyOn(storage, "list").mockResolvedValue({ heads: [], pending: [] });
  const props = { space, run, disabled: false, serial: 0 };
  const view = render(<SpaceFiles {...props} />);
  await waitFor(() => expect(get("save-as")).toBeEnabled());
  view.rerender(<SpaceFiles {...props} health={{ ...health, error: "NETWORK" }} />);
  view.rerender(<SpaceFiles {...props} health={health} />);
  const updated = { ...health, heads: ["second"] };
  view.rerender(<SpaceFiles {...props} disabled health={updated} />);
  await act(async () => {});
  expect(list).toHaveBeenCalledTimes(1);
  view.rerender(<SpaceFiles {...props} health={updated} />);
  await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
});

it("accepts a toggle during a short background probe and issues one command", async () => {
  const data: StorageStatus = {
    ...await storage.status(), active: null, spaces: [],
    connections: [{ id: "account", registered: true, label: "Feishu", account: "QA" }],
    datasets: [{ id: "notes", kind: "notes", confirmed: true, automatic: false, connection: "account", available: true }],
  };
  const admission = deferred<void>();
  let attempts = 0;
  vi.spyOn(storage, "status").mockImplementation(async () => ({ ...data }));
  mocks.invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== "storage_run") return harness.invoke(cmd, args);
    if (args.request.kind === "inventory") return storageStub(cmd, args);
    expect(args.request.action).toEqual({ op: "automatic", id: "notes", enabled: true });
    attempts++;
    await admission.promise;
    data.datasets![0].automatic = true;
  });
  render(<StoragePanel />);
  const toggle = await screen.findByTestId("storage-auto");
  data.active = { id: "poll", background: true, purpose: "probe", phase: "connecting", done: 0, total: null };
  await act(async () => storageActivity(false));
  expect(toggle).not.toHaveAttribute("aria-busy", "true");
  fireEvent.click(toggle);
  data.active = null;
  admission.resolve();
  await waitFor(() => expect(toggle).toHaveAttribute("aria-checked", "true"));
  expect(attempts).toBe(1);
  expect(screen.queryByRole("alert")).toBeNull();
});

it.each(["STORAGE_BUSY", "RESULT_UNKNOWN"])("does not replay a file dialog or approval after %s", async (error) => {
  mocks.invoke.mockRejectedValue(error);
  await expect(storage.file("space", { kind: "export", object: "file", version: "v1" })).rejects.toBe(error);
  await expect(storage.review("notes", { proof: "proof", choices: {} })).rejects.toBe(error);
  expect(mocks.invoke).toHaveBeenCalledTimes(2);
});

it("keeps migration in the browsed Drive folder and clears a closed picker’s destination", async () => {
  const pair = vi.spyOn(storage, "pair");
  render(<StoragePanel />);
  await click("connect");
  await click("migrate-notes");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("folder");
  await screen.findByTestId("storage-up");
  await click("next");
  expect(await screen.findByTestId("storage-dataset-dialog")).toHaveTextContent("Example");
  await click("dataset-saved");
  await click("dataset-bind");
  await screen.findByTestId("storage-dataset-summary");
  expect(pair).toHaveBeenCalledWith(expect.objectContaining({ folder: "sample", dataset: "notes" }));
  await click("dataset-later");
  await click("migrate-totp");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("next");
  const dialog = await screen.findByTestId("storage-dataset-dialog");
  expect(dialog).toHaveTextContent("My Drive");
  expect(dialog).not.toHaveTextContent("Example");
  await click("dataset-cancel");
  expect(pair).toHaveBeenCalledTimes(1);
});

it("discovers existing notes without publishing and resumes the same approved migration after Later", async () => {
  const pair = vi.spyOn(storage, "pair");
  const review = vi.spyOn(storage, "review");
  render(<StoragePanel />);
  await waitFor(() => expect(get("inventory-notes")).toHaveTextContent("2"));
  expect(pair).not.toHaveBeenCalled();
  expect(review).not.toHaveBeenCalled();
  await click("connect");
  await click("migrate-notes");
  await click("dataset-create");
  await click("independent");
  await click("next");
  await click("next");
  await screen.findByTestId("storage-dataset-saved");
  expect(get("dataset-bind")).toBeDisabled();
  await click("dataset-saved");
  await click("dataset-bind");
  await screen.findByTestId("storage-dataset-summary");
  await click("dataset-later");
  expect(pair).toHaveBeenCalledTimes(1);
  expect(review).not.toHaveBeenCalled();
  const { id } = await pair.mock.results[0].value;
  await click("migrate-notes");
  await screen.findByTestId("storage-dataset-apply");
  expect(pair).toHaveBeenCalledTimes(1);
  expect(review).toHaveBeenCalledWith(id);
  await click("dataset-apply");
  await waitFor(() => expect(get("dataset-summary")).toHaveTextContent("Sync completed"));
  await click("dataset-later");
  expect(get("auto")).toHaveAttribute("aria-checked", "false");
  await click("dataset-now");
  await click("details");
  await waitFor(() => expect(get("details-dialog")).toHaveTextContent("Last check"));
  await click("details-close");
  await click("manage-notes");
  expect(get("auto")).toHaveAttribute("aria-checked", "false");
  await click("dataset-history");
  await screen.findByTestId("storage-dataset-restore");
  const restore = vi.spyOn(storage, "restore");
  mocks.confirm.mockResolvedValueOnce(false);
  await click("dataset-restore");
  await waitFor(() => expect(mocks.confirm).toHaveBeenCalledTimes(1));
  expect(restore).toHaveBeenCalledTimes(1);
  const selected = restore.mock.calls[0][1];
  await click("dataset-restore");
  await screen.findByTestId("storage-dataset-restored");
  expect(restore).toHaveBeenCalledTimes(3);
  expect(restore).toHaveBeenLastCalledWith(id, selected, expect.any(String));
  expect(screen.getAllByTestId("storage-dataset-restore")).toHaveLength(2);
  await click("dataset-leave");
  await waitFor(() => expect(screen.queryByTestId("storage-dataset-review")).toBeNull());
});

it("requires explicit local file consent, and disabling auto keeps the binding until unlinked", async () => {
  render(<StoragePanel />);
  await click("connect");
  await click("create");
  expect(get("next")).toBeDisabled();
  await click("independent");
  await click("next");
  await click("next");
  await screen.findByTestId("storage-code-saved");
  await click("code-saved");
  await click("bind");
  await screen.findByTestId("storage-import-link");
  expect(get("files-auto")).toHaveAttribute("aria-checked", "false");
  const request = vi.spyOn(storage, "file");
  mocks.confirm.mockResolvedValueOnce(false);
  await click("import-link");
  await waitFor(() => expect(get("import-link")).toBeEnabled());
  expect(request).not.toHaveBeenCalled();
  await click("import-link");
  const path = await screen.findByTestId("storage-linked");
  expect(path).toHaveTextContent("/preview/sample.pdf");
  expect(request).toHaveBeenCalledWith(expect.any(String), {
    kind: "import", link: true, object: null, path: "", parents: [],
  });
  await click("files-auto");
  await waitFor(() => expect(get("files-auto")).toHaveAttribute("aria-checked", "true"));
  await click("files-auto");
  await waitFor(() => expect(get("files-auto")).toHaveAttribute("aria-checked", "false"));
  expect(path).toBeInTheDocument();
  await click("files-now");
  await click("details");
  await waitFor(() => expect(get("details-dialog")).toHaveTextContent("Last check"));
  await click("details-close");
  await click("unlink");
  await waitFor(() => expect(screen.queryByTestId("storage-linked")).toBeNull());
  expect(get("file")).toHaveTextContent("sample.pdf");
  await click("leave");
});
