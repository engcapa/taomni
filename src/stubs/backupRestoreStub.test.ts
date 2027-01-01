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

it("verifies only the reviewed standalone Browser member and leaves any pending restore untouched", () => {
  const path = "/preview/backups/old.taobak";
  const archiveKey = "taomni.stub.backup.archives.v1";
  const stagedKey = "taomni.stub.backup.staged.v1";
  const payload = { path: "browser/portable-v1.json", sizeBytes: 80, sha256: "a".repeat(64) };
  const manifest = {
    formatVersion: 1, appName: "Taomni", appVersion: "0.6.13", createdAt: 1, backupScope: "custom",
    encrypted: false, files: [payload],
  };
  const seed = (files: typeof payload[]) => localStorage.setItem(archiveKey, JSON.stringify({
    [path]: { manifest: { ...manifest, files }, encrypted: false },
  }));
  seed(manifest.files);
  const inspect = () => backupRestoreStub("backup_inspect", { path }) as { reviewId: string };
  const stage = (reviewId: string, vaultPassword?: string) =>
    backupRestoreStub("backup_stage_restore", { path, reviewId, vaultPassword });
  const first = inspect().reviewId;
  expect(stage(first)).toMatchObject({ manifest, restartRequired: false });
  expect(localStorage.getItem(stagedKey)).toBeNull();
  localStorage.setItem(stagedKey, "earlier pending restore");
  saveStubVault({ state: "unlocked", masterPassword: "current", entries: [] });
  expect(() => stage(first)).toThrow("VAULT_PASSWORD_REQUIRED");
  expect(() => stage(first, "old")).toThrow("VAULT_BAD_PASSWORD");
  expect(stage(first, "current")).toMatchObject({ manifest, restartRequired: false });
  expect(localStorage.getItem(stagedKey)).toBe("earlier pending restore");
  seed([{ ...payload, path: "configs/tunnels.json" }, payload]);
  expect(() => stage(first, "current")).toThrow("BACKUP_REVIEW_CHANGED");
  expect(localStorage.getItem(stagedKey)).toBe("earlier pending restore");
  expect(stage(inspect().reviewId, "current")).toMatchObject({ restartRequired: true });
  expect(localStorage.getItem(stagedKey)).toContain("configs/tunnels.json");
  expect(localStorage.getItem(stagedKey)).not.toContain("browser/portable-v1.json");
  expect(localStorage.getItem(stagedKey)).not.toContain("current");
  const pending = localStorage.getItem(stagedKey);
  for (const files of [
    [payload, payload],
    [payload, { ...payload, path: "Browser/portable-v1.json" }],
    [{ ...payload, path: "BROWSER/PORTABLE-V1.JSON" }],
    [{ ...payload, path: "browser/unknown.json" }],
  ]) {
    seed(files);
    expect(() => inspect()).toThrow("Invalid preview backup inventory");
    expect(() => stage(first, "current")).toThrow("Invalid preview backup inventory");
    expect(localStorage.getItem(stagedKey)).toBe(pending);
  }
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

it("R491 shows isolated staging refusals and never claims that permission changes ran", () => {
  const prior = location.href;
  try {
    const path = "/preview/shared-stage.taobak";
    window.history.replaceState(null, "", "/?agentRestoreFixture=staged-privacy");
    saveStubVault({ state: "unlocked", masterPassword: "current", entries: [] });
    rememberBackupPreview(path, { scope: "core", customOptions: null }, false);
    const inspect = () => backupRestoreStub("backup_inspect", { path });
    expect(inspect).toThrow("AGENT_STAGING_PRIVACY_REVIEW_REQUIRED");
    const restored = inspect() as { agentRestoreReview: string; agentStagingRecovery: { id: string } };
    expect(restored.agentRestoreReview).not.toBe(restored.agentStagingRecovery.id);
    const confirm = () => backupRestoreStub("backup_stage_restore", { path, vaultPassword: "current",
      agentRestoreReview: restored.agentRestoreReview, agentStagingRecovery: restored.agentStagingRecovery.id });
    expect(confirm).toThrow("AGENT_STAGING_PRIVACY_REVIEW_REQUIRED");
    expect(confirm).toThrow("AGENT_RESTORE_MAIN_REQUIRED");
    expect(localStorage.getItem("taomni.stub.backup.staged.v1")).toBeNull();
  } finally {
    window.history.replaceState(null, "", prior);
  }
});

it("consumes the preview consent before a missing receipt that mentions a password code", () => {
  const prior = location.href;
  try {
    const path = "/preview/unknown-stage.taobak";
    window.history.replaceState(null, "", "/?agentRestoreFixture=staged-uncertain");
    saveStubVault({ state: "unlocked", masterPassword: "current", entries: [] });
    rememberBackupPreview(path, { scope: "core", customOptions: null }, false);
    const result = backupRestoreStub("backup_inspect", { path }) as {
      agentRestoreReview: string; agentStagingRecovery: { id: string };
    };
    const submit = (vaultPassword: string) => backupRestoreStub("backup_stage_restore", {
      path, vaultPassword, agentRestoreReview: result.agentRestoreReview, agentStagingRecovery: result.agentStagingRecovery.id,
    });
    expect(() => submit("wrong")).toThrow(/^VAULT_BAD_PASSWORD$/);
    expect(() => submit("current")).toThrow(/^Missing receipt after VAULT_BAD_PASSWORD$/);
    expect(() => submit("current")).toThrow(/^AGENT_RESTORE_MAIN_REQUIRED$/);
    expect(localStorage.getItem("taomni.stub.backup.staged.v1")).toBeNull();
  } finally {
    window.history.replaceState(null, "", prior);
  }
});
