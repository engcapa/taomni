import { describe, expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { handoffFixture, subscribeReadHandoff } from "../../stubs/commands/orchestrationHandoff";
import { handoffSelection, matchesHandoffRead, readHandoffPreview, type HandoffPreview } from "./taskHandoff";
import type { OrchestrationTask } from "./ipc";
import type { DatabaseRecord } from "./databaseSession";

function setup(mysql = false, maria = false) {
  const state = createSeedState();
  if (maria) subscribeReadHandoff(state, "mariadb-read-handoff", "owner-a");
  else state.fixtureApplied = mysql ? "mysql-read-handoff" : "read-handoff";
  const source = state.tasks.find((row) => row.id === "T-145")!;
  Object.assign(source, {
    state: "running", slotHeld: true, dispatchState: "active",
    requestedScope: ["worktree:read", maria ? "db.mariadb.describe" : mysql ? "db.mysql.describe" : "db.postgres.describe"],
  });
  const target = state.tasks.find((row) => row.id === "T-147")!;
  const selected = handoffSelection(source, target, "diagnose", [maria ? "mariadbReadIssue" : mysql ? "mysqlReadIssue" : "readIssue"])!;
  const response = handoffFixture(state, "handoff.prepare",
    maria ? { ...selected, sourceSubscriptionId: "owner-a" } : selected, "request");
  const preview = response.result as HandoffPreview;
  const read = () => readHandoffPreview(response, "request", selected, target.agentId, Date.now(), source);
  return { state, source, target, selected, response, preview, read };
}

describe("receipt-backed database issue", () => {
  it("shows only one current worker and one bounded projection", () => {
    const { read, preview, selected, response, target, source } = setup();
    expect(read()).toEqual(preview);
    expect(preview.selectedItems).toEqual([{
      itemId: "readIssue", kind: "read_receipt", label: "internal", content: "postgresRoute", priority: 1,
    }]);
    expect(readHandoffPreview(response, "request", selected, target.agentId, Date.now(), { ...source, activeDispatchId: null })).toBeNull();
    expect(readHandoffPreview(response, "request", selected, target.agentId, Date.now(), { ...source, activeDispatchId: "replacement" })).toBeNull();
    preview.selectedItems[0].content = "postgresPermissions";
    preview.totalBytes = "postgresPermissions".length;
    expect(read()).toEqual(preview);
  });

  it("does not turn unrelated or stale scope into diagnostic authority", () => {
    const { source, target } = setup();
    expect(handoffSelection(source, target, "review", ["readIssue"])).toBeNull();
    const changes: Partial<OrchestrationTask>[] = [
      { requestedScope: ["db.postgres.describe"] },
      { requestedScope: ["worktree:read", "db.postgres.describe", "model.request"] },
      { requestedScope: ["worktree:read", "db.mysql.describe"] },
      { slotHeld: false }, { dispatchState: "fenced" }, { activeDispatchId: "" },
      { planOnly: true }, { parentTaskId: "parent" }, { state: "failed" },
    ];
    for (const change of changes) {
      expect(handoffSelection({ ...source, ...change }, target, "diagnose", ["readIssue"])).toBeNull();
    }
  });

  it.each([false, true])("rejects a fresh read older than its source task for mysql=%s", (mysql) => {
    const { read, preview, source } = setup(mysql);
    const start = preview.sourceRead!.startedAtMs;
    Object.assign(source, { createdAtMs: start, updatedAtMs: start + 1 });
    expect(read()).toEqual(preview);
    source.createdAtMs += 1;
    expect(read()).toBeNull();
  });

  it("checks the exact evidence shape, timestamps and bounded contents", () => {
    const attacks: ((p: HandoffPreview) => void)[] = [
      (p) => { delete p.sourceRead; },
      (p) => { p.sourceRead!.operationId = "a".repeat(36); },
      (p) => { p.sourceRead!.finishedAtMs = Date.now() + 100_000; },
      (p) => { p.sourceRead!.finishedAtMs = p.sourceRead!.startedAtMs - 1; },
      (p) => { p.sourceRead!.startedAtMs -= 1; },
      (p) => { p.sourceRead!.startedAtMs += 0.5; },
      (p) => { Object.assign(p.sourceRead!, { table: "private" }); },
      (p) => { p.selectedItems[0].kind = "task_fact"; },
      (p) => { p.selectedItems[0].content = "database"; p.totalBytes = "database".length; },
    ];
    for (const attack of attacks) {
      const { read, preview } = setup();
      expect(read()).toEqual(preview);
      attack(preview);
      expect(read()).toBeNull();
    }
  });
});

describe("independent MySQL column diagnosis", () => {
  it("requires one live column operation and the explicitly selected engine", () => {
    const { source, target, selected, preview, read } = setup(true);
    expect(selected.fields).toEqual(["mysqlReadIssue"]);
    expect(read()).toEqual(preview);
    expect(preview.selectedItems).toEqual([{
      itemId: "mysqlReadIssue", kind: "read_receipt", label: "internal", content: "mysqlPermissions", priority: 1,
    }]);
    preview.selectedItems[0].content = "mysqlRoute";
    preview.totalBytes = "mysqlRoute".length;
    expect(read()).toEqual(preview);
    expect(handoffSelection(source, target, "review", ["mysqlReadIssue"])).toBeNull();
    expect(handoffSelection(source, target, "diagnose", ["readIssue", "mysqlReadIssue"])).toBeNull();
    for (const requestedScope of [["db.mysql.describe"], ["worktree:read", "db.mysql.indexes"],
      ["worktree:read", "db.postgres.describe"], ["worktree:read", "db.mysql.describe", "model.request"]]) {
      expect(handoffSelection({ ...source, requestedScope }, target, "diagnose", ["mysqlReadIssue"])).toBeNull();
    }
  });

  it.each([true, false])("never borrows the other engine's category or source operation for mysql=%s", (mysql) => {
    const { read, preview } = setup(mysql);
    expect(read()).toEqual(preview);
    preview.selectedItems[0].content = mysql ? "postgresPermissions" : "mysqlPermissions";
    preview.totalBytes = preview.selectedItems[0].content.length;
    expect(read()).toBeNull();
    const next = setup(mysql);
    expect(next.read()).toEqual(next.preview);
    next.preview.sourceRead!.dispatchId = "stale";
    expect(next.read()).toBeNull();
  });

  it("rejects unapproved details, missing identity, extra columns and expired evidence", () => {
    const changes: ((p: HandoffPreview) => void)[] = [
      (p) => { delete p.sourceRead; },
      (p) => { p.sourceRead!.startedAtMs -= 1; },
      (p) => { Object.assign(p.sourceRead!, { serverUuid: "private" }); },
      (p) => { Object.assign(p.selectedItems[0], { columns: ["private"] }); },
      (p) => { p.selectedItems[0].kind = "task_fact"; },
      (p) => { p.selectedItems[0].itemId = "readIssue"; },
    ];
    for (const change of changes) {
      const { read, preview } = setup(true);
      expect(read()).toEqual(preview);
      change(preview);
      expect(read()).toBeNull();
    }
  });
});

describe("independent verification of a diagnostic preview against the original receipt", () => {
  function sample(mysql: boolean, maria = false) {
    const { preview } = setup(mysql, maria);
    const { operationId, dispatchId, startedAtMs, finishedAtMs } = preview.sourceRead!;
    const row: DatabaseRecord = { operationId, dispatchId, startedAtMs, updatedAtMs: finishedAtMs,
      state: mysql ? "permissions" : "route", expiresAtMs: preview.expiresAtMs };
    return { preview, row };
  }

  it("matches a MariaDB route or permission issue against the latest original read", () => {
    const { row, preview } = sample(false, true);
    const match = (...rows: DatabaseRecord[]) => matchesHandoffRead(preview, rows, Date.now());
    expect(match(row)).toBe(true);
    expect(match({ ...row, state: "permissions" })).toBe(false);
    expect(match(row, { ...row, operationId: crypto.randomUUID(), startedAtMs: row.startedAtMs + 1 })).toBe(false);
    preview.selectedItems[0].content = "mariadbPermissions";
    expect(match(row)).toBe(false);
    expect(match({ ...row, state: "permissions" })).toBe(true);
    preview.selectedItems[0].content = "mysqlPermissions";
    expect(match({ ...row, state: "permissions" })).toBe(false);
  });

  it.each([false, true])("matches the exact read at preparation and before sending (mysql=%s)", (mysql) => {
    const { row, preview } = sample(mysql);
    const match = (rows: DatabaseRecord[]) => matchesHandoffRead(preview, rows, Date.now());
    expect(match([row])).toBe(true);
    expect(match([])).toBe(false);
    expect(match([row, row])).toBe(false);
    for (const change of [
      { operationId: crypto.randomUUID() }, { dispatchId: "other" },
      { startedAtMs: row.startedAtMs + 1 }, { updatedAtMs: row.updatedAtMs - 1 },
      { expiresAtMs: row.expiresAtMs - 1 }, { state: "failed" as const }, { state: "consumed" as const },
    ]) expect(match([{ ...row, ...change }])).toBe(false);
    const changed = { ...row, state: mysql ? "route" as const : "permissions" as const };
    expect(match([changed])).toBe(false);
    preview.selectedItems[0].content = mysql ? "mysqlRoute" : "postgresPermissions";
    expect(match([row])).toBe(false);
    expect(match([changed])).toBe(true);
    preview.selectedItems[0].itemId = mysql ? "readIssue" : "mysqlReadIssue";
    expect(match([changed])).toBe(false);
  });

  it.each([false, true])("uses original start order when an older operation finishes later (mysql=%s)", (mysql) => {
    const { row, preview } = sample(mysql);
    const old = { ...row, operationId: crypto.randomUUID(), startedAtMs: row.startedAtMs - 1000,
      updatedAtMs: row.updatedAtMs + 1, expiresAtMs: row.expiresAtMs - 1000, dispatchId: "previous", state: "revoked" as const };
    const match = (rows: DatabaseRecord[]) => matchesHandoffRead(preview, rows, Date.now());
    expect(match([old, row])).toBe(true);
    expect(match([{ ...row, operationId: old.operationId }, row])).toBe(false);
    expect(match([row, { ...row, operationId: old.operationId }])).toBe(true);
    expect(match([row, { ...row, operationId: old.operationId, state: "revoked",
      startedAtMs: row.startedAtMs + 1, updatedAtMs: row.updatedAtMs - 1 }])).toBe(false);
    expect(matchesHandoffRead(preview, [row], row.expiresAtMs - 1)).toBe(true);
    expect(matchesHandoffRead(preview, [row], row.expiresAtMs)).toBe(false);
  });
});

describe("independent MariaDB selection", () => {
  it("binds preparation to the original owner without copying that handle into the preview", () => {
    const { state, selected, preview, read } = setup(false, true);
    expect(selected.fields).toEqual(["mariadbReadIssue"]);
    expect(read()).toEqual(preview);
    expect(preview.selectedItems).toEqual([{
      itemId: "mariadbReadIssue", kind: "read_receipt", label: "internal", content: "mariadbRoute", priority: 1,
    }]);
    expect(JSON.stringify(preview)).not.toContain("owner-a");
    for (const request of [selected, { ...selected, sourceSubscriptionId: "owner-b" }]) {
      expect(handoffFixture(state, "handoff.prepare", request, "bad").ok).toBe(false);
    }
    Object.assign(preview.selection, { sourceSubscriptionId: "owner-a" });
    expect(read()).toBeNull();
  });

  it("does not accept another engine, expanded scope or an unrelated purpose", () => {
    const { source, target, preview, read } = setup(false, true);
    for (const requestedScope of [["db.mariadb.describe"], ["worktree:read", "db.mysql.describe"],
      ["worktree:read", "db.postgres.describe"], ["worktree:read", "db.mariadb.describe", "model.request"]]) {
      expect(handoffSelection({ ...source, requestedScope }, target, "diagnose", ["mariadbReadIssue"])).toBeNull();
    }
    expect(handoffSelection(source, target, "review", ["mariadbReadIssue"])).toBeNull();
    expect(handoffSelection(source, target, "diagnose", ["mysqlReadIssue", "mariadbReadIssue"])).toBeNull();
    expect(handoffSelection(source, target, "diagnose", ["readIssue"])).toBeNull();
    preview.selectedItems[0].content = "mysqlRoute";
    preview.totalBytes = "mysqlRoute".length;
    expect(read()).toBeNull();
  });
});
