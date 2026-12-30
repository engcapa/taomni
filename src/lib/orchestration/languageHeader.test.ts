import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { definition, languageRecipes, references, rename } from "./languageJob";
import { headerDigest, inspectHeader, readHeaderLocations, startHeader, validHeader, type HeaderPreview } from "./languageHeader";
import { inspectJob, readJobHistory, type JobRecord } from "./workspaceJob";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { generation: "browser-stub-gen-1", taskId: "T-142", dispatchId: "disp-142" };
const review = "11111111-aaaa-4111-8555-aaaf0a8d0076";
const operationId = "ac90a730-89e4-4111-b3ef-c2287db48ff1";
const subscriptionId = "sub-owner";
const runId = "run-billing-1";
const agentId = "Codex";
const selected = languageRecipes.find((r) => r.action === references)!;
const source = "src/example.cpp";
const query = { identifier: "total", position: { line: 1, character: 20 }, dryRun: false };
const digest = "afbd8a80cc5b111e6221f6f861d2bba341e2ce2fc68772d628c9ae9d66dff898";
const target: HeaderPreview = {
  ...selected, query, relativePath: source, head: "a".repeat(40), base: "b".repeat(40),
  sha256: "d".repeat(64), bytes: 61, timeoutMs: 30000, header: {
    relativePath: "src/math.hpp", input: "/review/math.hpp", bytes: 46, sha256: "e".repeat(64), manifestDigest: digest,
  },
};
const request = () => inspectHeader(binding, subscriptionId, runId, agentId, selected, source, query, "math.hpp");
const position = (n: number) => ({ start: { line: 1, character: n }, end: { line: 1, character: n + 5 } });
const row = (): JobRecord => ({ operationId, view: "publicHeader", action: references, dispatchId: binding.dispatchId,
  state: "ready", recipe: selected.recipe, exitCode: 0, startedAtMs: Date.now(), updatedAtMs: Date.now(), expiresAtMs: Date.now() + 80000 });
const result = {
  query, operationId, action: references, recipe: selected.recipe, view: "publicHeader", exitCode: 0, sha256: target.sha256,
  headerSha256: target.header.sha256, headerDefinition: position(11),
  references: { source: [position(20), position(30)], header: [position(11)] },
};
const proposal = () => ({ ...binding, status: "review", review, runId, agentId, subscriptionId, expiresAtMs: Date.now() + 55000, target });

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
});

afterEach(() => { vi.unstubAllGlobals(); });

it("keeps header names as single sibling file names and rejects unrelated recipes and wrong source positions locally", async () => {
  for (const name of ["", "math.cpp", "src/math.h", "../math.h", ".math.h", "m.h.h", ".bashrc", "dir\\m.h",
    "/review/math.h", "Math.H", "credentials.h", "secret.hpp", "not sure.hpp", "bad.h\n", "x".repeat(65) + ".h"]) {
    expect(validHeader(source, name)).toBe(false);
  }
  expect(validHeader(source, "M2_v3-f.h")).toBe(true);
  expect(validHeader("x".repeat(507) + "/x.cpp", "math.h")).toBe(false);
  for (const tool of [languageRecipes.find((v) => v.action === rename)!, { ...selected, args: ["-include", "foreign"] }]) {
    await expect(inspectHeader(binding, subscriptionId, runId, agentId, tool, source, query, "math.hpp")).rejects.toThrow();
  }
  await expect(inspectHeader(binding, subscriptionId, runId, agentId, selected, source,
    { ...query, position: { line: 0, character: 20 } }, "math.hpp")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("checks the ordered digest, program, recipient and exact location before issuing the distinct start", async () => {
  expect(await headerDigest(target)).toBe(digest);
  const original = proposal();
  for (const change of [
    { subscriptionId: "other" }, { dispatchId: "other" }, { agentId: "other" }, { runId: "other" }, { expiresAtMs: Date.now() },
    { target: { ...target, input: "/review/other.cpp" } }, { target: { ...target, program: "/usr/bin/clangd" } },
    { target: { ...target, args: ["--bad"] } }, { target: { ...target, bytes: 62 } }, { target: { ...target, relativePath: "x.cpp" } },
    { target: { ...target, header: { ...target.header, bytes: 47 } } },
    { target: { ...target, header: { ...target.header, relativePath: "math.hpp" } } },
    { target: { ...target, header: { ...target.header, input: "/review/other.hpp" } } },
    { target: { ...target, header: { ...target.header, manifestDigest: "f".repeat(64) } } },
    { target: { ...target, header: { ...target.header, body: "hidden" } } },
    { target: { ...target, query: { ...query, identifier: "other" } } }, { target: { ...target, project: {} } },
  ]) {
    invoke.mockResolvedValueOnce({ ...original, ...change });
    await expect(request()).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "review", review, expiresAtMs: original.expiresAtMs, target });
  await expect(inspectJob(binding, selected, source, query)).rejects.toThrow();
  invoke.mockResolvedValueOnce(original);
  const approval = await request();
  await expect(startHeader(binding, "sub-next", approval)).rejects.toThrow();
  await expect(startHeader({ ...binding, dispatchId: "other" }, subscriptionId, approval)).rejects.toThrow();
  const response = { ...binding, status: "started", operationId, subscriptionId, review, expiresAtMs: Date.now() + 85000, manifestDigest: digest };
  invoke.mockResolvedValueOnce({ ...response, manifestDigest: "d".repeat(64) });
  await expect(startHeader(binding, subscriptionId, approval)).rejects.toThrow();
  expect(invoke.mock.calls.at(-1)?.[1].request.command).toEqual({ type: "publicHeader", pair: { subscriptionId,
    command: { type: "start", confirmed: true, publicSources: true, manifestDigest: digest, review } } });
});

it("refuses extra fields and history tags on unrelated recipes without changing the old untagged receipt", async () => {
  const item = row();
  const single = { ...item };
  delete single.view;
  const history = (r: object) => invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [r] });
  for (const record of [item, single]) {
    history(record);
    await expect(readJobHistory(binding, references)).resolves.toEqual([record]);
  }
  for (const invalid of [{ ...item, view: "project" }, { ...item, source: "/review/source.cpp" }, { ...item, exitCode: 1 }]) {
    history(invalid);
    await expect(readJobHistory(binding, references)).rejects.toThrow();
  }
  history({ ...item, recipe: "cpp-rename-preview", action: rename });
  await expect(readJobHistory(binding, rename)).rejects.toThrow();
  await expect(readHeaderLocations(binding, subscriptionId, single)).rejects.toThrow();
  await expect(readHeaderLocations(binding, subscriptionId, { ...item, state: "consumed" })).rejects.toThrow();
  await expect(readHeaderLocations(binding, subscriptionId, { ...item, action: definition })).rejects.toThrow();
});

it("permits empty header references with a distinct definition but never accepts foreign paths or fabricated positions", async () => {
  const item = row();
  const bound = { ...binding, status: "locations", operationId, subscriptionId, expiresAtMs: item.expiresAtMs };
  const inspect = () => readHeaderLocations(binding, subscriptionId, item);
  for (const valid of [result, { ...result, references: { source: [position(20)], header: [] } }]) {
    invoke.mockResolvedValueOnce({ ...bound, result: valid });
    await expect(inspect()).resolves.toEqual(valid);
  }
  for (const change of [
    { uri: "file:///etc/private" }, { operationId: review }, { view: "other" }, { exitCode: 1 },
    { headerSha256: target.sha256 }, { sha256: "0".repeat(64) }, { query: { ...query, dryRun: true } },
    { headerDefinition: { ...position(11), filename: "foreign.h" } }, { headerDefinition: position(8191) },
    { headerDefinition: { start: position(11).start, end: position(10).end } },
    { references: { source: [position(30)], header: [position(20)] } },
    { references: { source: [position(20), position(19)], header: [] } },
    { references: { source: [position(20), position(23)], header: [] } },
    { references: { source: [position(20)], header: [position(4), position(4)] } },
    { references: { source: [position(20)], header: Array.from({ length: 128 }, (_, i) => position(i * 5)) } },
  ]) {
    invoke.mockResolvedValueOnce({ ...bound, result: { ...result, ...change } });
    await expect(inspect()).rejects.toThrow();
  }
});
