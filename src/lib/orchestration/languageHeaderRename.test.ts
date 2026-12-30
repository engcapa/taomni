import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { languageRecipes, references, rename } from "./languageJob";
import { headersDigest, proof, readHeadersLocations, startHeaders, type HeadersPreview } from "./languageHeaders";
import {
  inspectRename, readRenamePreview, renameDigest, startRename, validRenameSelection, type RenamePreview,
} from "./languageHeaderRename";
import { readJobHistory, type JobRecord } from "./workspaceJob";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { generation: "gen-1", taskId: "T-141", dispatchId: "disp-141" };
const review = "f1000000-aaaa-4111-8555-aaaf0a8d0077";
const operationId = "ac90a730-89e4-4111-b3ef-c2287db48ff2";
const subscriptionId = "owner";
const runId = "run-1";
const agentId = "Claude Code";
const recipe = languageRecipes.find((r) => r.action === rename)!;
const source = "src/example.cpp";
const query = { identifier: "total", position: { line: 1, character: 20 }, dryRun: true, replacement: "amount" };
const names = ["bridge.hpp", "math.hpp"];
const manifestDigest = "57adaec3acf0eaa42682a04e913348a12524064c0efb62e7d486dc093500b238";
const target: HeadersPreview = {
  ...recipe, query, relativePath: source, head: "a".repeat(40), base: "b".repeat(40),
  sha256: "d".repeat(64), bytes: 63, timeoutMs: 30000, headerSet: { manifestDigest, members: [
    { ordinal: 1, parent: 0, relativePath: "src/bridge.hpp", input: "/review/bridge.hpp", bytes: 33, sha256: "e".repeat(64) },
    { ordinal: 2, parent: 1, relativePath: "src/math.hpp", input: "/review/math.hpp", bytes: 46, sha256: "f".repeat(64) },
  ] },
};
const inspect = (files = names, selected = query, tool = recipe) =>
  inspectRename(binding, subscriptionId, runId, agentId, tool, source, selected, files);
const proposal = () => ({ ...binding, status: "review", review, runId, agentId, subscriptionId,
  expiresAtMs: Date.now() + 55000, target: structuredClone(target) });
const row = (): JobRecord => ({ operationId, view: "publicRename", action: rename, dispatchId: binding.dispatchId,
  state: "ready", recipe: recipe.recipe, exitCode: 0, startedAtMs: Date.now(), updatedAtMs: Date.now(), expiresAtMs: Date.now() + 80000 });
const pos = (n: number) => ({ start: { line: 1, character: n }, end: { line: 1, character: n + 5 } });
const headerDigests = target.headerSet.members.map((m) => m.sha256);
const original = { operationId, subscriptionId, source: target.sha256, query, members: headerDigests };
const checked = target.headerSet.members.map(proof);
const result: RenamePreview = {
  query, operationId, action: rename, recipe: "cpp-rename-preview", view: "publicRename", exitCode: 0, sha256: target.sha256,
  headerDigests, headerDefinition: { ordinal: 2, range: pos(11) },
  changes: { source: [pos(20), pos(30)], headers: [[], [pos(11)]] },
  candidateDigests: ["1".repeat(64), headerDigests[0], "2".repeat(64)],
};

function read(value: unknown, patch: Record<string, unknown> = {}) {
  const record = row();
  invoke.mockResolvedValueOnce({ ...binding, status: "locations", subscriptionId, result: value,
    expiresAtMs: record.expiresAtMs, operationId, ...patch });
  return readRenamePreview(binding, subscriptionId, record, original);
}

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
});
afterEach(() => { vi.unstubAllGlobals(); });

it("requires one to eight unique siblings and two public identifiers on the exact preview recipe", async () => {
  const files = Array.from({ length: 8 }, (_, i) => "Math_" + i + ".h");
  expect(validRenameSelection(source, files, query)).toBe(true);
  expect(validRenameSelection(source, [names[0]], query)).toBe(true);
  for (const invalid of [[], [...files, "a.hpp"], [...names, "Math.hpp"], ["a/b.h"], ["../name.h"], ["secret.h"], ["a.cpp"]]) {
    await expect(inspect(invalid)).rejects.toThrow();
  }
  for (const invalid of ["main", "this", "__name", "mod__id", "apiKey", "passwd", "AKIA8", "abc".repeat(8), "ghr_value"]) {
    for (const key of ["identifier", "replacement"]) await expect(inspect(names, { ...query, [key]: invalid })).rejects.toThrow();
  }
  await expect(inspect(names, { ...query, position: { line: 0, character: 20 } })).rejects.toThrow();
  await expect(inspect(names, { ...query, dryRun: false })).rejects.toThrow();
  await expect(inspect(names, query, { ...recipe, args: ["--execute"] })).rejects.toThrow();
  await expect(inspect(names, query, languageRecipes.find((r) => r.action === references)!)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("recomputes a separate manifest including the replacement and bound owner before presenting a receipt", async () => {
  expect(await renameDigest(target)).toBe(manifestDigest);
  expect(await headersDigest(target)).not.toBe(manifestDigest);
  for (const patch of [
    { subscriptionId: "other" }, { runId: "other" }, { agentId: "other" }, { generation: "new" },
    { taskId: "other" }, { dispatchId: "reused" }, { expiresAtMs: Date.now() }, { expiresAtMs: Date.now() + 62000 },
    { target: { ...target, query: { ...query, replacement: "other" } } },
    { target: { ...target, write: true } }, { target: { ...target, input: "/tmp/other.cpp" } },
    { target: { ...target, headerSet: { ...target.headerSet, manifestDigest: await headersDigest(target) } } },
  ]) {
    invoke.mockResolvedValueOnce({ ...proposal(), ...patch });
    await expect(inspect()).rejects.toThrow();
  }
  for (const patch of [{ ordinal: 1 }, { parent: 2 }, { parent: 0 }, { sha256: headerDigests[0] },
    { bytes: 131073 }, { relativePath: "elsewhere/math.hpp" }, { targetPath: "x" }]) {
    const reply = proposal();
    Object.assign(reply.target.headerSet.members[1], patch);
    reply.target.headerSet.manifestDigest = await renameDigest(reply.target);
    invoke.mockResolvedValueOnce(reply);
    await expect(inspect()).rejects.toThrow();
  }
});

it("binds the requested query through asynchronous inspection and the displayed receipt through the decision", async () => {
  const token = structuredClone(query);
  invoke.mockResolvedValueOnce(proposal());
  const waiting = inspect(names, token);
  token.replacement = "changed";
  await expect(waiting).rejects.toThrow();
  invoke.mockResolvedValueOnce(proposal());
  const approved = await inspect();
  approved.target.query.replacement = "changed";
  await expect(startRename(binding, subscriptionId, approved, checked)).rejects.toThrow();
  approved.target.query.replacement = query.replacement;
  await expect(startRename(binding, subscriptionId, approved, checked)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("sends only the exact ordered acknowledgments once in the mandatory preview envelope", async () => {
  invoke.mockResolvedValueOnce(proposal());
  const approved = await inspect();
  await expect(startHeaders(binding, subscriptionId, approved, checked)).rejects.toThrow();
  const started = { ...binding, status: "started", view: "publicRename", operationId, review,
    manifestDigest, subscriptionId, expiresAtMs: Date.now() + 85000 };
  invoke.mockResolvedValueOnce(started);
  await expect(startRename(binding, subscriptionId, approved, checked)).resolves.toBe(operationId);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_workspace_job", { request: { ...binding,
    command: { type: "publicRename", previewOnly: true, preview: { subscriptionId, command: {
      type: "start", review, manifestDigest, reviewedHeaders: checked, confirmed: true, publicSources: true,
    } } } } });
  await expect(startRename(binding, subscriptionId, approved, checked)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("consumes altered, cross-owner and lost decisions without an implicit start or retry", async () => {
  for (const [id, checks] of [[subscriptionId, [...checked].reverse()], ["changed", checked], [subscriptionId, [checked[0]]]] as const) {
    invoke.mockResolvedValueOnce(proposal());
    const approved = await inspect();
    await expect(startRename(binding, id, approved, [...checks])).rejects.toThrow();
    await expect(startRename(binding, subscriptionId, approved, checked)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(3);
  invoke.mockResolvedValueOnce(proposal());
  const approved = await inspect();
  invoke.mockRejectedValueOnce(new Error("lost"));
  await expect(startRename(binding, subscriptionId, approved, checked)).rejects.toThrow();
  await expect(startRename(binding, subscriptionId, approved, checked)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(5);
});

it("retains unmarked single-file history but rejects borrowed views, recipes and hidden payloads", async () => {
  const { view, ...single } = row();
  expect(view).toBe("publicRename");
  for (const record of [single, row()]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [record] });
    await expect(readJobHistory(binding, rename)).resolves.toEqual([record]);
  }
  for (const item of [{ ...row(), view: "publicHeaders" }, { ...row(), action: references, recipe: "cpp-references" },
    { ...row(), write: true }, { ...row(), exitCode: 1 }] as const) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [item] });
    await expect(readJobHistory(binding, item.action)).rejects.toThrow();
  }
});

it("does not request an old, foreign, consumed or non-preview projection", async () => {
  await expect(readHeadersLocations(binding, subscriptionId, row())).rejects.toThrow();
  for (const record of [row(), { ...row(), state: "consumed" }, { ...row(), view: "publicHeader" },
    { ...row(), dispatchId: "new" }, { ...row(), expiresAtMs: Date.now() }] as const) {
    await expect(readRenamePreview(binding, subscriptionId, record, { ...original, subscriptionId: "other" })).rejects.toThrow();
    if (record.state !== "ready" || record.view !== "publicRename" || record.dispatchId !== binding.dispatchId
      || record.expiresAtMs <= Date.now()) await expect(readRenamePreview(binding, subscriptionId, record)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("accepts a complete projection including an unchanged transit header but rejects embedded bodies and identity changes", async () => {
  await expect(read(result)).resolves.toEqual(result);
  for (const change of [{ source: "code" }, { uri: "/tmp/host" }, { write: true }, { view: "publicHeaders" },
    { query: { ...query, dryRun: false } }, { query: { ...query, replacement: "changed" } },
    { headerDigests: [...headerDigests].reverse() }, { sha256: "a".repeat(64) },
    { candidateDigests: result.candidateDigests.slice(1) }, { candidateDigests: [target.sha256, ...headerDigests] },
    { candidateDigests: ["1".repeat(64), "2".repeat(64), "3".repeat(64)] },
  ]) await expect(read({ ...result, ...change })).rejects.toThrow();
  for (const patch of [{ taskId: "other" }, { operationId: review }, { subscriptionId: "other" }, { expiresAtMs: 1 }]) {
    await expect(read(result, patch)).rejects.toThrow();
  }
});

it("requires the origin, definition, order, non-overlap and exact UTF-16 identifier lengths in each file", async () => {
  const { changes } = result;
  for (const source of [[], [pos(30)], [pos(20), pos(23)], [pos(20), pos(20)], [pos(30), pos(20)],
    [pos(20), pos(8188)], [pos(20), { ...pos(30), end: { line: 1, character: 31 } }]]) {
    await expect(read({ ...result, changes: { ...changes, source } })).rejects.toThrow();
  }
  for (const headerDefinition of [{ ordinal: 0, range: pos(11) }, { ordinal: 3, range: pos(11) },
    { ordinal: 1, range: pos(11) }, { ordinal: 2, range: pos(10) }]) {
    await expect(read({ ...result, headerDefinition })).rejects.toThrow();
  }
  await expect(read({ ...result, changes: { ...changes, headers: [[pos(11)]] } })).rejects.toThrow();
});

it("limits the combined edits including the header definition to exactly 128", async () => {
  const source = Array.from({ length: 127 }, (_, i) => pos(20 + i * 6));
  const changes = { ...result.changes, source };
  await expect(read({ ...result, changes })).resolves.toMatchObject({ changes });
  await expect(read({ ...result, changes: { ...changes, source: [...source, pos(8120)] } })).rejects.toThrow();
});
