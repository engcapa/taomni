import { afterEach, expect, it } from "vitest";
import { backupRestoreStub, rememberBackupPreview } from "./backupRestoreStub";
import { saveStubVault } from "./commands/vault";

afterEach(() => localStorage.clear());

it("lists and removes only registered backups in the renderer's preview directory", () => {
  for (const path of ["/preview/backups/manual.taobak", "/preview/export.taobak",
    "/preview/backups/nested/custom.taobak", "/preview/backups/notes.txt"]) {
    rememberBackupPreview(path, { scope: "core", customOptions: null }, false);
  }
  const list = () => backupRestoreStub("backup_list_history", {});
  const remove = (fileName: string) => backupRestoreStub("backup_delete_item", { fileName });
  expect(list()).toEqual([{
    fileName: "manual.taobak", filePath: "/preview/backups/manual.taobak", sizeBytes: 0,
    isEncrypted: false, modifiedAt: expect.any(Number),
  }]);
  for (const fileName of ["../export.taobak", "nested/custom.taobak", "notes.txt", "missing.taobak"]) {
    expect(() => remove(fileName)).toThrow("unavailable");
  }
  expect(list()).toHaveLength(1);
  remove("manual.taobak");
  expect(list()).toEqual([]);
  expect(() => backupRestoreStub("backup_inspect", { path: "/preview/backups/manual.taobak" })).toThrow("unavailable");
  expect(backupRestoreStub("backup_inspect", { path: "/preview/export.taobak" })).toHaveProperty("files");
});

it("rejects a changed preview inventory until that same path is inspected again", () => {
  const path = "/preview/backups/mixed.taobak";
  rememberBackupPreview(path, { scope: "core", customOptions: null }, false);
  const inspect = () => backupRestoreStub("backup_inspect", { path }) as { reviewId: string };
  const first = inspect().reviewId;
  expect(first).toBeTruthy();
  rememberBackupPreview(path, { scope: "custom", customOptions: { includeVault: false } }, false);
  expect(() => backupRestoreStub("backup_stage_restore", { path, reviewId: first })).toThrow("BACKUP_REVIEW_CHANGED");
  expect(localStorage.getItem("taomni.stub.backup.staged.v1")).toBeNull();
  const next = inspect().reviewId;
  expect(next).not.toEqual(first);
  expect(backupRestoreStub("backup_stage_restore", { path, reviewId: next })).toMatchObject({ restartRequired: true });
});

it("keeps failed verification unstaged and never persists the submitted password", () => {
  saveStubVault({ state: "unlocked", masterPassword: "current", entries: [] });
  localStorage.setItem("taomni.stub.mfa.v1", JSON.stringify({ accounts: [{ id: "account" }] }));
  rememberBackupPreview("/preview/manual.taobak", { scope: "core", customOptions: null }, false);
  expect(backupRestoreStub("backup_inspect", { path: "/preview/manual.taobak" })).toMatchObject({
    files: [{ path: "databases/vault.db" }, { path: "databases/mfa.db" }],
  });
  for (const password of [undefined, "wrong"]) {
    expect(() => backupRestoreStub("backup_stage_restore", { path: "/preview/manual.taobak", vaultPassword: password })).toThrow();
    expect(localStorage.getItem("taomni.stub.backup.staged.v1")).toBeNull();
  }
  expect(backupRestoreStub("backup_stage_restore", { path: "/preview/manual.taobak", vaultPassword: "current" })).toMatchObject({ restartRequired: true });
  expect(localStorage.getItem("taomni.stub.backup.staged.v1")).not.toContain("current");
  expect(() => backupRestoreStub("backup_stage_restore", { path: "/missing", vaultPassword: "current" })).toThrow("unavailable");
});

it("keeps archive metadata fixed to the backup range and does not invent native encrypted verification", () => {
  rememberBackupPreview("/preview/custom.taobak", { scope: "custom", customOptions: { includeVault: false, includeMfa: false } }, false);
  saveStubVault({ state: "unlocked", masterPassword: "later", entries: [] });
  localStorage.setItem("taomni.stub.mfa.v1", JSON.stringify({ accounts: [{ id: "added-later" }] }));
  expect(backupRestoreStub("backup_inspect", { path: "/preview/custom.taobak" })).toMatchObject({ files: [] });
  rememberBackupPreview("/preview/encrypted.taobak", { scope: "core", customOptions: null }, true);
  expect(() => backupRestoreStub("backup_inspect", { path: "/preview/encrypted.taobak", password: "anything" })).toThrow("requires native");
});
