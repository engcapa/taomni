import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { headerNavigationExample } from "../../stubs/commands/orchestrationHeaderNavigation";
import type { HeadersLocations, HeadersPreview } from "./languageHeaders";
import type { HeaderLocations } from "./languageHeader";
import { definition, languageRecipes, references } from "./languageJob";
import { dismissLocation, locationCurrent, navigationGroups, revealLocation, reviewLocation, shortLine,
  type Audience, type Selection } from "./headerNavigation";
import type { JobRecord } from "./workspaceJob";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const original = window.location.href;
const binding = { generation: "gen-1", taskId: "T-142", dispatchId: "disp-142" };
const operationId = "ac90a730-89e4-4111-b3ef-c2287db48ff2";
const selected = languageRecipes.find((r) => r.action === references)!;
const query = { identifier: "total", position: { line: 1, character: 20 }, dryRun: false };
const target: HeadersPreview = {
  ...selected, query, relativePath: "src/example.cpp", head: "a".repeat(40), base: "b".repeat(40),
  sha256: "d".repeat(64), bytes: 63, timeoutMs: 30000, headerSet: { manifestDigest: "c".repeat(64), members: [
    { ordinal: 1, parent: 0, relativePath: "src/bridge.hpp", input: "/review/bridge.hpp", bytes: 72, sha256: "e".repeat(64) },
    { ordinal: 2, parent: 1, relativePath: "src/math.hpp", input: "/review/math.hpp", bytes: 46, sha256: "f".repeat(64) },
  ] },
};
const at = (line: number, character: number) => ({ start: { line, character }, end: { line, character: character + 5 } });
const headerDigests = target.headerSet.members.map((m) => m.sha256);
const locations: HeadersLocations = {
  query, operationId, action: references, recipe: selected.recipe, view: "publicHeaders", exitCode: 0, sha256: target.sha256,
  headerDigests, headerDefinition: { ordinal: 2, range: at(1, 11) },
  references: { source: [at(1, 20), at(1, 30)], headers: [[at(2, 28)], []] },
};
const chosen = navigationGroups(locations)[1].choices[0];
let owner: Audience;
let row: JobRecord;
const preview = (selection = chosen) => reviewLocation(owner, locations, selection);
const calls = (action: string) => invoke.mock.calls.filter(([, args]) => args.request.command.navigation.command.type === action);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=language-job&headers=1&navigate=1");
  owner = { ...binding, subscriptionId: "main-1", operationId, agentId: "Codex", runId: "run-billing-1",
    expiresAtMs: Date.now() + 80_000 };
  row = { operationId, view: "publicHeaders", action: references, dispatchId: binding.dispatchId,
    state: "ready", recipe: selected.recipe, exitCode: 0, startedAtMs: Date.now(), updatedAtMs: Date.now(),
    expiresAtMs: owner.expiresAtMs };
  invoke.mockReset().mockImplementation(async (cmd, args) => {
    expect(cmd).toBe("orchestration_workspace_job");
    expect(args.request).toEqual({ ...binding, command: expect.any(Object) });
    return headerNavigationExample(row, binding, target, owner.subscriptionId, args.request.command);
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
  window.history.replaceState({}, "", original);
});

it("navigates original use, exact definition and reported references without inventing an empty header hit", () => {
  const groups = navigationGroups(locations);
  expect(groups.map((g) => g.key)).toEqual(["origin", "definition", "source", "header-1"]);
  expect(groups[1].choices).toEqual([{ ordinal: 2, occurrence: 0, identifier: "total", line: 1, character: 11,
    kind: "definition", view: "publicHeaders", sha256: headerDigests[1] }]);
  expect(groups[2].choices[1]).toMatchObject({ ordinal: 0, occurrence: 2, kind: "reference", character: 30 });
  expect(groups[3].choices[0]).toMatchObject({ ordinal: 1, occurrence: 1, line: 2, character: 28 });
  const one: HeaderLocations = { ...locations, action: definition, view: "publicHeader", headerDefinition: at(1, 11),
    headerSha256: headerDigests[0], references: undefined };
  expect(navigationGroups(one).map((g) => g.key)).toEqual(["origin", "definition"]);
  const all = navigationGroups({ ...locations, headerDigests: Array.from({ length: 8 }, (_, i) => String(i + 1).repeat(64)),
    references: { source: [at(1, 20)], headers: Array.from({ length: 8 }, () => [at(1, 15)]) } });
  expect(all).toHaveLength(11);
});

it("issues no request for a location outside the original array or an unapproved identity", async () => {
  const altered: Selection[] = [
    { ...chosen, ordinal: 1 }, { ...chosen, kind: "origin" }, { ...chosen, view: "publicHeader" },
    { ...chosen, occurrence: 2 }, { ...chosen, sha256: target.sha256 }, { ...chosen, line: 2 },
    { ...chosen, character: 12 }, { ...chosen, identifier: "other" },
  ];
  for (const bad of altered) await expect(preview(bad)).rejects.toThrow();
  for (const edits of [{ subscriptionId: "" }, { dispatchId: null }, { operationId: "other" }, { expiresAtMs: Date.now() }]) {
    await expect(reviewLocation({ ...owner, ...edits }, locations, chosen)).rejects.toThrow();
  }
  expect(shortLine({ ...chosen, character: 235 })).toBe(true);
  expect(shortLine({ ...chosen, character: 236 })).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});

it("shows only the reviewed line and never accepts an old review or an extra readback field", async () => {
  const entry = await preview();
  expect(entry).not.toHaveProperty("text");
  expect(entry.target.fileName).toBe("math.hpp");
  await expect(revealLocation(owner, entry, false)).rejects.toThrow();
  await expect(revealLocation(owner, { ...entry }, true)).rejects.toThrow();
  await expect(revealLocation({ ...owner, subscriptionId: "different" }, entry, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const result = await revealLocation(owner, entry, true);
  expect(result.ticket).not.toBe(entry.ticket);
  expect(result.text).toBe("inline int total() { return 7; }");
  const sent = calls("show")[0][1].request.command.navigation.command;
  expect(sent).toEqual({ type: "show", selection: chosen, proof: entry.proof, ticket: entry.ticket,
    publicLine: true, ownerOnly: true });
  expect(calls("current")).toHaveLength(1);
  await expect(revealLocation(owner, entry, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...result, status: "current" });
  await expect(locationCurrent(owner, result)).rejects.toThrow();
  await dismissLocation(owner, result);
  await expect(locationCurrent(owner, result)).rejects.toThrow();
  await expect(dismissLocation(owner, result)).rejects.toThrow();
  expect(calls("show")).toHaveLength(1);
});

it("checks every target field, receipt identity, recipient and position on review", async () => {
  const good = await preview();
  for (const change of [
    { dispatchId: "other" }, { taskId: "other" }, { generation: "other" }, { subscriptionId: "other" },
    { operationId: crypto.randomUUID() }, { text: "private" }, { proof: "0".repeat(64) }, { expiresAtMs: Date.now() + 31_000 },
  ]) {
    invoke.mockResolvedValueOnce({ ...good, ...change });
    await expect(preview()).rejects.toThrow();
  }
  for (const change of [
    { fileName: "../test.hpp" }, { fileName: "demo.cpp" }, { fileName: "password.hpp" },
    { agentId: "other" }, { runId: "other" }, { manifestDigest: "invalid" }, { lineSha256: "invalid" },
    { selection: { ...chosen, ordinal: 1 } }, { selection: { ...chosen, character: 14 } }, { selection: { ...chosen, pid: 7 } },
  ]) {
    invoke.mockResolvedValueOnce({ ...good, target: { ...good.target, ...change } });
    await expect(preview()).rejects.toThrow();
  }
  good.target.selection.ordinal++;
  await expect(revealLocation(owner, good, true)).rejects.toThrow();
});

it("rejects interrupted, conflicting or unsafe text even when the selected token still matches", async () => {
  for (const change of [
    { text: "inline int total() { return 8; }" }, { text: "inline int total(); // hidden" },
    { text: "inline int total();\u001b[31m" }, { text: "inline int total();  \nnext" },
    { text: "inline int total();\u202e" }, { text: "inline int total(); user@host" },
    { text: "inline int total(); " + "x".repeat(249) }, { text: "inline int total_; " },
    { proof: "4".repeat(64) }, { operationId: crypto.randomUUID() }, { expiresAtMs: Date.now() + 15_000 },
    { source: "/host" }, { start: { line: 1, character: 11 } },
  ]) {
    const grant = await preview();
    invoke.mockResolvedValueOnce({ ...binding, subscriptionId: owner.subscriptionId, operationId,
      status: "visible", text: "inline int total() { return 7; }", ticket: crypto.randomUUID(),
      proof: grant.proof, expiresAtMs: Date.now() + 8_000, ...change });
    await expect(revealLocation(owner, grant, true)).rejects.toThrow();
    await expect(revealLocation(owner, grant, true)).rejects.toThrow();
  }
  expect(calls("current")).toHaveLength(0);
});

it("discards uncertain replies, requires a live status read and never revives an expired decision", async () => {
  const ticket = await preview();
  window.history.replaceState({}, "", "/?navigate=1&expiredLine=1");
  await expect(revealLocation(owner, ticket, true)).rejects.toThrow();
  await expect(revealLocation(owner, ticket, true)).rejects.toThrow();
  expect(calls("show")).toHaveLength(1);
  expect(calls("current")).toHaveLength(1);
  const next = await preview();
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(next.expiresAtMs + 1);
  await expect(revealLocation(owner, next, true)).rejects.toThrow();
  expect(calls("show")).toHaveLength(1);
});

it("keeps a pending close bound to that review even after a later request supersedes it", async () => {
  const first = await preview();
  const next = await preview(navigationGroups(locations)[2].choices[1]);
  await expect(dismissLocation(owner, first)).rejects.toThrow();
  const current = await revealLocation(owner, next, true);
  expect(current.text).toBe("int main() { return total() + total(); }");
  row.state = "consumed";
  await expect(locationCurrent(owner, current)).rejects.toThrow();
});
