import { afterEach, expect, it, vi } from "vitest";
import { historyBinding, type HistoryIndex } from "./historySearch";
import {
  checkComparison, clearComparison, comparisonRun, previewComparison, searchComparison, validComparison,
  validComparisonSelection, type ComparisonRequest, type ComparisonRun, type ComparisonView,
} from "./historyComparison";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const suffix = (n: number) => "10000000000040008000" + n.toString().padStart(12, "0");
const nonce = (n: number) => "35569226-8551-4c3a-828f-" + n.toString().padStart(12, "0");

function example() {
  const runs: ComparisonRun[] = [1, 2, 3, 4].map((n) => ({
    runId: "run-" + suffix(n), createdAtMs: 100 + n, state: n === 2 ? "settled" : "active",
  }));
  const members = runs.map((run, n) => {
    const index: HistoryIndex = {
      indexRef: nonce(n), indexed: 40, excluded: 2, source: "tasks", revision: 3, state: n === 1 ? "limited" : "ready",
    };
    return { run, index };
  });
  const context = { generation: "current", runId: runs[0].runId };
  const caller = { ...context, subscriptionId: "first", context: nonce(20) };
  const request: ComparisonRequest = {
    caller, query: "payment", anchor: members[0].index,
    selection: { projectId: "project", runs, source: "tasks" },
  };
  const before: ComparisonView = structuredClone({
    ...context, context: caller.context, review: nonce(21), expiresAtMs: Date.now() + 59_000,
    members, results: null,
  });
  const results = members.map(({ run, index }, n) => ({
    runId: run.runId,
    hits: { ...historyBinding(index), entities: n === 2 ? [] : ["task-" + suffix(n)], more: false },
  }));
  const response = structuredClone({ ...before, results });
  return { request, before, response, results };
}

afterEach(() => { invoke.mockReset(); });

it("binds the anchor, source, complete ordered list and verified owner scope", () => {
  const { request, before, response } = example();
  expect(validComparisonSelection(request)).toBe(true);
  expect(validComparison(before, request, "preview")).toBe(true);
  expect(validComparison(response, request, "search", before)).toBe(true);
  expect(validComparison(before, request, "check", before)).toBe(true);
  expect(validComparison(response, request, "check", before)).toBe(false);
  expect(validComparison(response, request, "search")).toBe(false);
  expect(validComparison(before, request, "search", before)).toBe(false);
  expect(validComparison(response, request, "preview")).toBe(false);
  const stale = structuredClone(request);
  stale.anchor.revision++;
  expect(validComparison(before, stale, "preview")).toBe(false);
  for (const change of [
    { context: nonce(22) }, { generation: "other" }, { runId: "run-" + suffix(2) },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 500_000 },
    { review: "invalid" }, { review: request.caller.context }, { extra: "hidden" },
    { members: before.members.slice(0, 3) }, { members: [...before.members].reverse() },
  ]) expect(validComparison({ ...before, ...change }, request, "preview")).toBe(false);
});

it("rejects reordered receipts, duplicated indexes, changed grants, leaked snippets and hidden extra members", () => {
  const { request, response, before } = example();
  const fail = (change: (view: typeof response) => void) => {
    const value = structuredClone(response);
    change(value);
    expect(validComparison(value, request, "search", before)).toBe(false);
  };
  fail((v) => v.results.reverse());
  fail((v) => v.results.pop());
  fail((v) => v.results.push(v.results[0]));
  fail((v) => { v.review = nonce(37); });
  fail((v) => v.expiresAtMs--);
  fail((v) => v.members[3].index.excluded--);
  fail((v) => v.members[1].run.createdAtMs++);
  fail((v) => { v.members[1].run.state = "active"; });
  fail((v) => { v.members[1].index.state = "ready"; });
  fail((v) => { v.members[1].index.indexRef = v.members[2].index.indexRef; });
  fail((v) => { v.results[1].hits.indexRef = v.members[2].index.indexRef; });
  fail((v) => { v.results[1].hits.entities = v.results[0].hits.entities; });
  fail((v) => { v.results[1].hits.entities = ["native-session-id"]; });
  fail((v) => { v.results[1].hits.entities = ["task-" + suffix(3).toUpperCase().replace("1", "F")]; });
  fail((v) => { Object.assign(v.results[1].hits, { snippet: "hidden" }); });
  fail((v) => { Object.assign(v.members[3].run, { title: "hidden" }); });
  fail((v) => { Object.assign(v.members[1].index, { terms: ["hidden"] }); });
  fail((v) => { Object.assign(v.results[2], { body: "hidden" }); });
});

it("requires proof of truncation and enforces source-specific identifiers across the whole group", () => {
  for (const source of ["objective", "events", "sessions"] as const) {
    const { request, response, before } = example();
    request.selection.source = source;
    for (const member of [request.anchor, ...response.members.map((m) => m.index), ...before.members.map((m) => m.index)]) {
      member.source = source;
      if (source === "objective") Object.assign(member, { revision: 2, state: "ready", indexed: 1, excluded: 0 });
    }
    response.results.forEach(({ hits }, i) => {
      const entities = source === "objective" ? [response.members[i].run.runId]
        : source === "sessions" ? ["sess-disp-" + suffix(i)]
          : Array.from({ length: 20 }, (_, n) => String(100 + 21 * i + n));
      Object.assign(hits, historyBinding(response.members[i].index), { entities, more: source === "events" });
    });
    expect(validComparison(response, request, "search", before)).toBe(true);
    const hit = response.results[1].hits;
    if (source === "events") {
      hit.entities.pop();
      expect(validComparison(response, request, "search", before)).toBe(false);
      hit.entities.push("9223372036854775808");
    } else {
      hit.entities = [source === "objective" ? response.members[0].run.runId : "sess-disp-edited"];
    }
    expect(validComparison(response, request, "search", before)).toBe(false);
  }
});

it("checks deliberate run membership, query, lifetime and exact action envelopes before IPC", async () => {
  const { before, request, response } = example();
  const run = {
    projectId: "p", id: request.caller.runId, state: "active" as const, createdAtMs: 101,
    leadAgent: "Codex", policyVersion: "v1", baseRef: "main", objective: "local",
  };
  expect(comparisonRun(run)).toEqual(request.selection.runs[0]);
  expect(comparisonRun({ ...run, state: "frozen" })).toBeUndefined();
  expect(comparisonRun({ ...run, state: "archived" })).toBeUndefined();
  expect(comparisonRun({ ...run, id: "visible-label" })).toBeUndefined();
  for (const rows of [[], [before.members[0].run], [before.members[0].run, before.members[0].run],
    [...request.selection.runs].reverse(), [...request.selection.runs, before.members[0].run]]) {
    await expect(previewComparison({ ...request, selection: { ...request.selection, runs: rows } })).rejects.toThrow();
  }
  await expect(previewComparison({ ...request, query: "x\ny" })).rejects.toThrow();
  await expect(searchComparison(request, { ...before, expiresAtMs: 1 })).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(before).mockResolvedValueOnce(response).mockResolvedValueOnce(before)
    .mockResolvedValueOnce({ context: nonce(8), cleared: true });
  const preview = await previewComparison(request);
  expect(await searchComparison(request, preview)).toEqual(response);
  await checkComparison(request, preview);
  await expect(clearComparison(request.caller)).rejects.toThrow();
  expect(invoke.mock.calls.map(([, args]) => args.request.command.action)).toEqual([
    { type: "preview", selection: request.selection, query: request.query },
    { type: "search", review: before.review, members: before.members, query: request.query, confirmed: true },
    { type: "check", review: before.review, members: before.members },
    { type: "clear" },
  ]);
});
