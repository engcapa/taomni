import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { definition, languageRecipes, references, rename } from "./languageJob";
import { readHeaderLocations } from "./languageHeader";
import {
  headersDigest, inspectHeaders, proof, readHeadersLocations, startHeaders, validHeaders, type HeadersPreview,
} from "./languageHeaders";
import { readJobHistory, type JobRecord } from "./workspaceJob";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { generation: "gen-1", taskId: "T-142", dispatchId: "disp-142" };
const review = "f1000000-aaaa-4111-8555-aaaf0a8d0077";
const operationId = "ac90a730-89e4-4111-b3ef-c2287db48ff2";
const subscriptionId = "owner";
const runId = "run-1";
const agentId = "Codex";
const selected = languageRecipes.find((r) => r.action === references)!;
const source = "src/example.cpp";
const query = { identifier: "total", position: { line: 1, character: 20 }, dryRun: false };
const names = ["bridge.hpp", "math.hpp"];
const manifestDigest = "58a74139f5558cc92c10beaaa90e24ac991d021b62fca8af9aad3db35f18dade";
const target: HeadersPreview = {
  ...selected, query, relativePath: source, head: "a".repeat(40), base: "b".repeat(40),
  sha256: "d".repeat(64), bytes: 63, timeoutMs: 30000, headerSet: { manifestDigest, members: [
    { ordinal: 1, parent: 0, relativePath: "src/bridge.hpp", input: "/review/bridge.hpp", bytes: 72, sha256: "e".repeat(64) },
    { ordinal: 2, parent: 1, relativePath: "src/math.hpp", input: "/review/math.hpp", bytes: 46, sha256: "f".repeat(64) },
  ] },
};
const request = (files = names, token = query) => inspectHeaders(binding, subscriptionId, runId, agentId, selected, source, token, files);
const proposal = () => ({ ...binding, status: "review", review, runId, agentId, subscriptionId,
  expiresAtMs: Date.now() + 55000, target: structuredClone(target) });
const row = (): JobRecord => ({ operationId, view: "publicHeaders", action: references, dispatchId: binding.dispatchId,
  state: "ready", recipe: selected.recipe, exitCode: 0, startedAtMs: Date.now(), updatedAtMs: Date.now(), expiresAtMs: Date.now() + 80000 });
const pos = (n: number) => ({ start: { line: 1, character: n }, end: { line: 1, character: n + 5 } });
const headerDigests = target.headerSet.members.map((m) => m.sha256);
const result = {
  query, operationId, action: references, recipe: selected.recipe, view: "publicHeaders", exitCode: 0, sha256: target.sha256,
  headerDigests, headerDefinition: { ordinal: 2, range: pos(11) },
  references: { source: [pos(20), pos(30)], headers: [[pos(28)], []] },
};
const original = { operationId, subscriptionId, source: target.sha256, query, members: headerDigests };

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
});

afterEach(() => { vi.unstubAllGlobals(); });

it("requires an independent group of two to eight exact header siblings on an unchanged lookup recipe", async () => {
  const files = Array.from({ length: 8 }, (_, i) => "Math_" + i + ".h");
  expect(validHeaders(source, files)).toBe(true);
  for (const bad of [[], [names[0]], [...files, "Extra.hpp"], [...names, "Bridge.hpp"], [...names, "math.hpp"],
    ["m.h", "../math.h"], ["m.h", "src/math.h"], ["m.h", "/review/math.h"], ["x.h", "credentials.h"],
    ["math.h", "source.cpp"], ["m.h", "cache.H"], ["m.h", "cache.h\n"], ["m.h", ""]]) {
    await expect(request(bad)).rejects.toThrow();
  }
  for (const tool of [languageRecipes.find((r) => r.action === rename)!, { ...selected, args: ["-I/host"] }]) {
    await expect(inspectHeaders(binding, subscriptionId, runId, agentId, tool, source, query, names)).rejects.toThrow();
  }
  await expect(request(names, { ...query, position: { line: 0, character: 20 } })).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("recomputes the complete ordered receipt and fails closed on mismatched provenance or extra content", async () => {
  expect(await headersDigest(target)).toBe(manifestDigest);
  for (const patch of [
    { generation: "new" }, { dispatchId: "new" }, { taskId: "other" }, { agentId: "other" }, { runId: "other" },
    { subscriptionId: "new" }, { expiresAtMs: Date.now() }, { expiresAtMs: Date.now() + 70000 },
    { target: { ...target, args: ["-I/tmp"] } }, { target: { ...target, input: "/host/file.cpp" } },
    { target: { ...target, head: target.base } }, { target: { ...target, query: { ...query, identifier: "foreign" } } },
    { target: { ...target, project: {} } }, { target: { ...target, headerSet: { ...target.headerSet, manifestDigest: "e".repeat(64) } } },
  ]) {
    invoke.mockResolvedValueOnce({ ...proposal(), ...patch });
    await expect(request()).rejects.toThrow();
  }
  for (const change of [{ ordinal: 1 }, { parent: 2 }, { parent: 0 }, { parent: -1 }, { sha256: headerDigests[0] },
    { sha256: target.sha256 }, { input: "/review/other.hpp" }, { relativePath: "math.hpp" },
    { path: "/tmp/leak" }, { bytes: 131073 }, { bytes: 0 }]) {
    const reply = proposal();
    Object.assign(reply.target.headerSet.members[1], change);
    // Even a self-consistent digest cannot authorize an invalid shape.
    reply.target.headerSet.manifestDigest = await headersDigest(reply.target);
    invoke.mockResolvedValueOnce(reply);
    await expect(request()).rejects.toThrow();
  }
  const changed = proposal();
  changed.target.headerSet.members[0].bytes++;
  invoke.mockResolvedValueOnce(changed);
  await expect(request()).rejects.toThrow();
});

it("accepts a branching tree at the exact size limit and rejects excess bytes or a reopened branch", async () => {
  const files = ["first.h", "sub.h", "second.h", "last.h"];
  const token = { ...query, position: { line: 2, character: 1 } };
  for (const kind of ["valid", "excess", "reopen"]) {
    const reply = proposal();
    const preview = reply.target;
    preview.query = token;
    preview.headerSet.members = files.map((name, i) => ({
      ordinal: i + 1, parent: [0, 1, 0, kind === "reopen" ? 1 : 3][i], sha256: String(i + 1).repeat(64),
      relativePath: "src/" + name, input: "/review/" + name,
      bytes: i === 3 ? 131072 - preview.bytes + Number(kind === "excess") : 131072,
    }));
    preview.headerSet.manifestDigest = await headersDigest(preview);
    invoke.mockResolvedValueOnce(reply);
    if (kind === "valid") await expect(request(files, token)).resolves.toEqual(reply);
    else await expect(request(files, token)).rejects.toThrow();
  }
});

it("sends each checked role once and will not replay a lost, altered or mismatched start receipt", async () => {
  const checks = target.headerSet.members.map(proof);
  const approve = () => {
    invoke.mockResolvedValueOnce(proposal());
    return request();
  };
  const response = { ...binding, review, status: "started", subscriptionId, manifestDigest, view: "publicHeaders",
    operationId, expiresAtMs: Date.now() + 85000 };
  const checked = await approve();
  expect(invoke.mock.calls.at(-1)?.[1].request.command).toEqual({ type: "publicHeaders", set: { subscriptionId,
    command: { type: "inspect", recipe: selected.recipe, relativePath: source, headerNames: names, query } } });
  invoke.mockResolvedValueOnce(response);
  await expect(startHeaders(binding, subscriptionId, checked, checks)).resolves.toEqual(operationId);
  expect(invoke.mock.calls.at(-1)?.[1].request.command).toEqual({ type: "publicHeaders", set: { subscriptionId,
    command: { type: "start", review, confirmed: true, publicSources: true, manifestDigest, reviewedHeaders: checks } } });
  await expect(startHeaders(binding, subscriptionId, checked, checks)).rejects.toThrow();
  await expect(startHeaders(binding, subscriptionId, structuredClone(checked), checks)).rejects.toThrow();
  for (const wrong of [checks.slice(1), [...checks].reverse(), [checks[0], checks[0]], [checks[0], { ...checks[1], bytes: 47 }]]) {
    await expect(startHeaders(binding, subscriptionId, await approve(), wrong)).rejects.toThrow();
  }
  const modified = await approve();
  modified.target.headerSet.members.reverse();
  await expect(startHeaders(binding, subscriptionId, modified, checks)).rejects.toThrow();
  await expect(startHeaders(binding, "other", await approve(), checks)).rejects.toThrow();
  await expect(startHeaders({ ...binding, dispatchId: "other" }, subscriptionId, await approve(), checks)).rejects.toThrow();
  const starts = () => invoke.mock.calls.filter(([, arg]) => arg.request.command.set.command.type === "start").length;
  expect(starts()).toBe(1);
  for (const change of [{ view: "publicHeader" }, { subscriptionId: "other" }, { manifestDigest: "1".repeat(64) }, { review: operationId }]) {
    const next = await approve();
    invoke.mockResolvedValueOnce({ ...response, ...change });
    await expect(startHeaders(binding, subscriptionId, next, checks)).rejects.toThrow();
    await expect(startHeaders(binding, subscriptionId, next, checks)).rejects.toThrow();
  }
  expect(starts()).toBe(5);
});

it("keeps the paired, untagged and grouped history and location contracts disjoint", async () => {
  const item = row();
  const history = (r: object) => invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [r] });
  history(item);
  await expect(readJobHistory(binding, references)).resolves.toEqual([item]);
  history({ ...item, action: rename, recipe: "cpp-rename-preview" });
  await expect(readJobHistory(binding, rename)).rejects.toThrow();
  history({ ...item, headerDigests });
  await expect(readJobHistory(binding, references)).rejects.toThrow();
  invoke.mockClear();
  await expect(readHeaderLocations(binding, subscriptionId, item)).rejects.toThrow();
  for (const view of [undefined, "publicHeader"] as const) {
    await expect(readHeadersLocations(binding, subscriptionId, { ...item, view })).rejects.toThrow();
  }
  await expect(readHeadersLocations(binding, subscriptionId, { ...item, state: "consumed" })).rejects.toThrow();
  await expect(readHeadersLocations(binding, "other", item, original)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const response = { ...binding, status: "locations", operationId, subscriptionId, expiresAtMs: item.expiresAtMs };
  const match = { ...item, action: definition, recipe: "cpp-definition" } as const;
  invoke.mockResolvedValueOnce({ ...response, result: { ...result, action: definition, recipe: match.recipe } });
  await expect(readHeadersLocations(binding, subscriptionId, match)).rejects.toThrow();
});

it("validates original digest order, every group and one combined budget including the selected source range", async () => {
  const item = row();
  const bound = { ...binding, status: "locations", operationId, subscriptionId, expiresAtMs: item.expiresAtMs };
  const inspect = () => readHeadersLocations(binding, subscriptionId, item, original);
  const many = Array.from({ length: 126 }, (_, i) => pos(i * 5));
  for (const valid of [result, { ...result, references: { source: result.references.source, headers: [[], many] } }]) {
    invoke.mockResolvedValueOnce({ ...bound, result: valid });
    await expect(inspect()).resolves.toEqual(valid);
  }
  for (const change of [
    { uri: "file:///rejected" }, { operationId: review }, { view: "publicHeader" }, { exitCode: 1 },
    { headerDigests: [...headerDigests].reverse() }, { sha256: "e".repeat(64) }, { query: { ...query, identifier: "other" } },
    { headerDefinition: { ordinal: 3, range: pos(11) } }, { headerDefinition: { ordinal: 0, range: pos(11) } },
    { headerDefinition: { ordinal: 1, range: pos(8191) } }, { headerDefinition: { ...result.headerDefinition, path: "leak" } },
    { references: { source: [pos(30)], headers: [[], []] } }, { references: { source: [pos(20)], headers: [[]] } },
    { references: { source: [pos(20)], headers: [[pos(7), pos(8)], []] } },
    { references: { source: result.references.source, headers: [many, [pos(11)]] } },
  ]) {
    invoke.mockResolvedValueOnce({ ...bound, result: { ...result, ...change } });
    await expect(inspect()).rejects.toThrow();
  }
});
