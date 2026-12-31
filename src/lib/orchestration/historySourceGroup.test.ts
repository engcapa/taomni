import { afterEach, expect, it, vi } from "vitest";
import { historyBinding, historySources, type HistoryIndex } from "./historySearch";
import type { ComparisonRun } from "./historyComparison";
import {
  approveSource, checkSources, previewSources, sourceWords, validSourceReply, validSourceRequest,
  type SourceRequest, type SourceView,
} from "./historySourceGroup";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const suffix = (n: number) => "ab004000000040008000" + String(n).padStart(12, "0");
const nonce = (n: number) => "75569226-8551-4c3a-828f-" + String(n).padStart(12, "0");
const endpoint = "orchestration_history_search";

function make() {
  const members = historySources.map((source, i) => {
    const run: ComparisonRun = { runId: "run-" + suffix(i), createdAtMs: 100 + i, state: i ? "active" : "settled" };
    const many = source === "events" || source === "tasks";
    const index: HistoryIndex = {
      source, indexRef: nonce(i), state: source === "events" ? "limited" : "ready",
      revision: many ? 3 : 2, indexed: many ? 44 : 1, excluded: many ? 2 : 0,
    };
    return { run, index };
  });
  const owner = { runId: members[0].run.runId, generation: "g" };
  const caller = { ...owner, subscriptionId: "sub-owner", context: nonce(50) };
  const entries = members.map(({ run, index }) => ({ run, source: index.source }));
  const request: SourceRequest = structuredClone({
    caller, selection: { projectId: "p", entries, anchor: members[0].index }, query: "trail 账册",
  });
  const values = [
    [owner.runId], Array.from({ length: 9 }, (_, n) => "task-" + suffix(n + 10)),
    Array.from({ length: 9 }, (_, n) => String(n + 1)), ["sess-disp-" + suffix(3)],
  ];
  const results = members.map(({ index, run }, i) => ({
    runId: run.runId, hits: { ...historyBinding(index), entities: values[i], more: i === 1 || i === 2 },
  }));
  const base: SourceView = {
    ...owner, context: caller.context, review: nonce(60), members, limit: 20, approvedCount: 0,
    expiresAtMs: Date.now() + 58_000, challenge: nonce(20), results: null,
  };
  function at(n: number, check = false): SourceView {
    return structuredClone({
      ...base, approvedCount: n, challenge: n === 4 ? null : nonce(n + 20), results: n === 4 && !check ? results : null,
    });
  }
  return { request, at, results };
}

afterEach(() => { invoke.mockReset(); });

it("validates one literal query for all indexes including Han, punctuation and secret exclusions", () => {
  for (const q of ["trail 账册", "one two three four five six seven eight", "中".repeat(32), "a".repeat(256),
    "event.task-id_34", "alpha  beta"]) expect(sourceWords(q)).toBe(true);
  for (const q of ["", " ", " leading", "tail ", "one two three four five six seven eight nine", "*", "...",
    "a".repeat(257), "汉".repeat(33), "a \n b", "a\tb", "raw\u202esecret", "a@b", "password=secret", "path/file",
    "Bearer abcdefghijk", "basic abcdefghi", "ghp_faketoken", "xoxs-000000000", "sk-proj-synthetic",
    "eyJ123456.abcdefghi.12345678"]) expect(sourceWords(q), q).toBe(false);
});

it("rejects noncanonical projects, duplicate, unknown and changed source or run selection", () => {
  const { request } = make();
  expect(validSourceRequest(request)).toBe(true);
  const fail = (edit: (r: SourceRequest) => void) => {
    const next = structuredClone(request);
    edit(next);
    expect(validSourceRequest(next)).toBe(false);
  };
  fail((r) => r.selection.entries.reverse());
  fail((r) => { r.selection.entries[1].source = "objective"; });
  fail((r) => { r.selection.entries[3].run = r.selection.entries[1].run; });
  fail((r) => r.selection.entries.splice(1));
  fail((r) => r.selection.entries.push(r.selection.entries[0]));
  fail((r) => { r.selection.projectId = "p "; });
  fail((r) => { r.selection.projectId = "p".repeat(513); });
  fail((r) => { r.selection.anchor.revision = 3; });
  fail((r) => { r.selection.anchor.source = "events"; });
  fail((r) => { r.selection.anchor.indexRef = "old"; });
  fail((r) => { r.selection.entries[2].run.runId = "run-legacy"; });
  fail((r) => { r.selection.entries[2].run.createdAtMs = 0; });
  fail((r) => { r.caller.subscriptionId = ""; });
  fail((r) => { Object.assign(r.selection, { alias: "selected" }); });
  fail((r) => { Object.assign(r.selection.entries[2], { file: "rejected" }); });
  fail((r) => { Object.assign(r.selection.entries[2].run, { title: "rejected" }); });
});

it("requires exact replies for each step and a separate, empty visibility receipt after release", () => {
  const { request, at } = make();
  expect(validSourceReply(request, at(0), "previewSources")).toBe(true);
  expect(validSourceReply(request, at(1), "previewSources")).toBe(false);
  expect(validSourceReply(request, at(0), "previewSources", at(0))).toBe(false);
  for (let i = 1; i <= 4; i++) {
    expect(validSourceReply(request, at(i), "approveSource", at(i - 1))).toBe(true);
    expect(validSourceReply(request, at(i), "approveSource", at(i))).toBe(false);
    expect(validSourceReply(request, at(i), "approveSource")).toBe(false);
    expect(validSourceReply(request, at(i), "checkSources", at(i - 1))).toBe(false);
  }
  expect(validSourceReply(request, at(4, true), "checkSources", at(4))).toBe(true);
  expect(validSourceReply(request, at(4, true), "checkSources", at(4, true))).toBe(false);
  expect(validSourceReply(request, at(4), "checkSources", at(4))).toBe(false);
  expect(validSourceReply(request, at(4), "approveSource", at(2))).toBe(false);
  expect(validSourceReply(request, at(4, true), "approveSource", at(3))).toBe(false);
});

it("burns each challenge before sending the exact reviewed target and echoes only projections on recheck", async () => {
  const { request, at } = make();
  const used = new Set<string>();
  invoke.mockResolvedValueOnce(at(0));
  let view = await previewSources(request);
  expect(invoke).toHaveBeenNthCalledWith(1, endpoint, { request: {
    generation: "g", runId: request.caller.runId, command: {
      type: "cross", subscriptionId: "sub-owner", context: request.caller.context,
      action: { type: "previewSources", selection: request.selection, query: request.query },
    },
  } });
  for (let n = 0; n < 4; n++) {
    invoke.mockResolvedValueOnce(at(n + 1));
    const approved = approveSource(request, view, used);
    expect(used.has(view.challenge!)).toBe(true);
    await expect(approveSource(request, view, used)).rejects.toThrow();
    const action = invoke.mock.calls[n + 1][1].request.command.action;
    expect(action).toEqual({
      type: "approveSource", review: view.review, members: view.members, target: view.members[n],
      challenge: view.challenge, confirmed: true, query: request.query,
    });
    view = await approved;
  }
  invoke.mockResolvedValueOnce(at(4, true));
  await checkSources(request, view);
  const final = invoke.mock.calls[5][1].request.command.action;
  expect(final).toEqual({ type: "checkSources", review: view.review, members: view.members, projection: view.results });
  expect(invoke).toHaveBeenCalledTimes(6);
});

it("does not accept a missing, repeated or transplanted challenge or partial disclosure", async () => {
  const { request, at } = make();
  for (const challenge of [null, "invalid", at(0).challenge, at(0).review, request.caller.context,
    request.selection.anchor.indexRef]) {
    const response = { ...at(1), challenge };
    expect(validSourceReply(request, response, "approveSource", at(0))).toBe(false);
  }
  expect(validSourceReply(request, { ...at(1), results: at(4).results }, "approveSource", at(0))).toBe(false);
  const spent = new Set([at(0).challenge!]);
  invoke.mockResolvedValueOnce({ ...at(2), challenge: at(0).challenge });
  await expect(approveSource(request, at(1), spent)).rejects.toThrow();
  await expect(approveSource(request, at(1), spent)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("permits empty groups but rejects uneven, excessive or unproven truncation", () => {
  const { at, request } = make();
  const verify = (view: SourceView) => validSourceReply(request, view, "approveSource", at(3));
  const empty = at(4);
  empty.results!.forEach(({ hits }) => { hits.entities = []; hits.more = false; });
  expect(verify(empty)).toBe(true);
  const short = at(4);
  short.results![1].hits.entities.pop();
  expect(verify(short)).toBe(false);
  const uneven = at(4);
  uneven.results![1].hits.entities.pop();
  uneven.results![2].hits.entities.push("25");
  expect(verify(uneven)).toBe(false);
  uneven.results![1].hits.more = false;
  expect(verify(uneven)).toBe(true);
  const over = at(4);
  over.results![1].hits.entities.push("task-" + suffix(35));
  expect(verify(over)).toBe(false);
  const fabricated = at(4);
  fabricated.results![0].hits.more = true;
  expect(verify(fabricated)).toBe(false);
});

it("refuses late membership changes, duplicated IDs, wrong revisions and hidden text anywhere in the group", () => {
  const { at, request } = make();
  const fail = (edit: (v: SourceView) => void) => {
    const v = at(4);
    edit(v);
    expect(validSourceReply(request, v, "approveSource", at(3))).toBe(false);
  };
  fail((v) => { v.expiresAtMs--; });
  fail((v) => { v.expiresAtMs = Date.now() - 1; });
  fail((v) => { v.expiresAtMs = Date.now() + 120_000; });
  fail((v) => { v.context = nonce(83); });
  fail((v) => { v.review = nonce(82); });
  fail((v) => { v.generation = "other"; });
  fail((v) => { v.runId = v.members[2].run.runId; });
  fail((v) => { v.members[1].run.createdAtMs++; });
  fail((v) => { v.members[1].index.excluded--; });
  fail((v) => { v.members[2].index.state = "ready"; });
  fail((v) => { v.members[1].index.indexRef = v.members[2].index.indexRef; });
  fail((v) => v.members.reverse());
  fail((v) => v.results!.reverse());
  fail((v) => v.results!.pop());
  fail((v) => { v.results![1].hits.revision++; });
  fail((v) => { v.results![1].hits.entities[0] = v.results![1].hits.entities[1]; });
  fail((v) => { v.results![2].hits.entities[0] = "9223372036854775808"; });
  fail((v) => { v.results![2].hits.entities[0] = "001"; });
  fail((v) => { v.results![3].hits.entities[0] = "sess-private"; });
  fail((v) => { v.results![0].hits.entities[0] = v.members[1].run.runId; });
  fail((v) => { Object.assign(v, { resultText: "hidden" }); });
  fail((v) => { Object.assign(v.members[1].run, { title: "hidden" }); });
  fail((v) => { Object.assign(v.members[2].index, { terms: ["hidden"] }); });
  fail((v) => { Object.assign(v.results![1], { body: "hidden" }); });
  fail((v) => { Object.assign(v.results![2].hits, { snippet: "hidden" }); });
});

it("refuses missing or replayed receipts and rejects invalid requests before IPC", async () => {
  const { request, at } = make();
  await expect(previewSources({ ...request, query: "password=test" })).rejects.toThrow();
  await expect(approveSource(request, at(0), new Set(["other"]))).rejects.toThrow();
  await expect(checkSources(request, at(2))).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(at(1));
  await expect(previewSources(request)).rejects.toThrow();
  invoke.mockResolvedValueOnce(at(4));
  await expect(checkSources(request, at(4))).rejects.toThrow();
  const used = new Set<string>();
  invoke.mockRejectedValueOnce(new Error());
  await expect(approveSource(request, at(0), used)).rejects.toThrow();
  await expect(approveSource(request, at(0), used)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});
