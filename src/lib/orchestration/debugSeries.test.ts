import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  disclosures, seriesDisclosures, inspectDebug, readDebug, startDebug, stopDebug, validQuestion, withdrawDebug,
  type Audience, type Question,
} from "./debugStep";
import { debugExample } from "../../stubs/commands/orchestrationDebug";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const old = location.href;
const target: Audience = {
  dispatchId: "disp-141", taskId: "T-141", generation: "g", subscriptionId: "main1",
  runId: "run-billing-1", agentId: "Claude Code",
};
const position: Question = { relativePath: "sum.public.c", line: 4, variable: "total" };
const wire = { generation: "g", dispatchId: "disp-141", taskId: "T-141" };
const session = () => {
  const scope = {};
  invoke.mockImplementation(async (cmd: string, args) => {
    expect(cmd).toBe("orchestration_workspace_job");
    expect(args.request).toEqual({ ...wire, command: expect.any(Object) });
    return debugExample(scope, wire, args.request.command);
  });
};
beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=debug-step&series=1");
  invoke.mockReset();
  session();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
  window.history.replaceState({}, "", old);
});

const batch = { ...position, stepCount: 4 };
const steps = [4, 5, 6, 7, 8];
const cmd = (index: number) => invoke.mock.calls[index][1].request.command.sample.command;
const inspect = () => inspectDebug(target, batch);

it("validates count and final line before inspection and keeps one-step questions separate", async () => {
  for (const stepCount of [0, 1, 1.5, -1, 5, 30, NaN, Infinity]) {
    await expect(inspectDebug(target, { ...position, stepCount })).rejects.toThrow();
  }
  for (const stepCount of [2, 3, 4]) {
    expect(validQuestion({ ...position, line: 127 - stepCount, stepCount })).toBe(true);
    await expect(inspectDebug(target, { ...position, line: 128 - stepCount, stepCount })).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
  await inspectDebug(target, position);
  expect(cmd(0)).toEqual({ type: "inspect", ...position });
  const offer = await inspect();
  expect(cmd(1)).toEqual({ type: "inspectSteps", ...batch });
  expect(offer.target).toMatchObject({ stepCount: 4, view: "debugSteps", stopLines: steps });
});

it("rejects any conflicting series preview or substitution of the single-step review", async () => {
  const single = await inspectDebug(target, position);
  const series = await inspect();
  invoke.mockResolvedValueOnce(single);
  await expect(inspect()).rejects.toThrow();
  invoke.mockResolvedValueOnce(series);
  await expect(inspectDebug(target, position)).rejects.toThrow();
  for (const changed of [
    { stepCount: 3 }, { view: "publicHeaders" }, { stopLines: [4, 5, 6, 7] },
    { stopLines: [4, 6, 5, 7, 8] }, { stopLines: [4, 5, 6, 7, 7] }, { line: 5 }, { variable: "scale" },
    { nextLine: 6 }, { predicted: [1, 2] },
  ]) {
    invoke.mockResolvedValueOnce({ ...series, target: { ...series.target, ...changed } });
    await expect(inspect()).rejects.toThrow();
  }
  series.target.stopLines?.reverse();
  await expect(startDebug(target, series, seriesDisclosures)).rejects.toThrow();
});

it("binds all seven ordered decisions, the exact recipient and all lines to one start", async () => {
  const entry = await inspect();
  for (const wrong of [disclosures, ...seriesDisclosures.map((key) => seriesDisclosures.filter((k) => k !== key)),
    [...seriesDisclosures].reverse()]) await expect(startDebug(target, entry, wrong)).rejects.toThrow();
  for (const changed of [{ dispatchId: "other" }, { taskId: "T-142" }, { runId: "other" },
    { agentId: "other" }, { subscriptionId: "main2" }]) {
    await expect(startDebug({ ...target, ...changed }, entry, seriesDisclosures)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(1);
  const started = await startDebug(target, entry, seriesDisclosures);
  expect(started.stepCount).toBe(4);
  expect(cmd(1)).toEqual({ type: "startSteps", approval: { review: entry.review, targetDigest: entry.target.targetDigest,
    sha256: entry.target.source.sha256, variable: "total", line: 4, ...Object.fromEntries(disclosures.map((k) => [k, true])) },
  batch: { runId: target.runId, dispatchId: target.dispatchId, agentId: target.agentId, releaseAllSteps: true,
    stepCount: 4, stopLines: steps } });
  await expect(startDebug(target, entry, seriesDisclosures)).rejects.toThrow();
  await expect(withdrawDebug(target, entry)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("checks series mode and order on the acknowledgement itself before accepting a start", async () => {
  for (const extra of [{ view: "other" }, { stepCount: 3 }, { stopLines: [4, 6, 5, 7, 8] }, { source: "hidden" }]) {
    const entry = await inspect();
    invoke.mockResolvedValueOnce({ ...wire, subscriptionId: target.subscriptionId, status: "started", review: entry.review,
      targetDigest: entry.target.targetDigest, operationId: crypto.randomUUID(), expiresAtMs: Date.now() + 30_000,
      view: "debugSteps", stepCount: 4, stopLines: steps, ...extra });
    await expect(startDebug(target, entry, seriesDisclosures)).rejects.toThrow();
    await expect(startDebug(target, entry, seriesDisclosures)).rejects.toThrow();
  }
});

it("requires a complete projection with all locations and signed integers and no hidden fields", async () => {
  const offer = await inspect();
  const initial = await startDebug(target, offer, seriesDisclosures);
  const expected = { ...batch, ...initial };
  const read = () => readDebug(target, expected, true);
  const page = await read();
  const current = page.current!;
  const good = current.sample;
  if (!good || !("view" in good)) throw new Error("missing series");
  expect(good.stops).toEqual(steps.map((line, i) => ({ line, value: [21, 42, -3, 21, 1][i] })));
  await expect(readDebug(target, expected)).rejects.toThrow();
  for (const changed of [{ ...expected, stepCount: undefined }, { ...expected, stepCount: 3 }, { ...expected, line: 5 },
    { ...expected, variable: "other" }, { ...expected, operationId: crypto.randomUUID() }]) {
    await expect(readDebug(target, changed, true)).rejects.toThrow();
  }
  const fake = (extra: object) => invoke.mockResolvedValueOnce({ ...page, ...wire, subscriptionId: target.subscriptionId,
    current: { ...current, ...extra } });
  for (const change of [{ state: "reading" }, { stepCount: 3 }, { stopLines: [4, 5, 6, 8, 7] },
    { view: "debugStep" }, { header: "file" }, { stepCount: 5 }]) {
    fake(change);
    await expect(read()).rejects.toThrow();
  }
  const badStops = [good.stops.slice(0, -1), [...good.stops].reverse(),
    ...[-2147483649, 2147483648, 0.1, "21", null].map((value) => good.stops.map((s, i) => i === 2 ? { ...s, value } : s)),
    good.stops.map((s, i) => i === 2 ? { ...s, conditional: true } : s)];
  for (const change of [{ view: "publicHeaders" }, { action: "dap.evaluate" }, { variable: "other" }, { stepCount: 3 },
    { operationId: crypto.randomUUID() }, { locals: [] }, ...badStops.map((stops) => ({ stops }))]) {
    fake({ sample: { ...good, ...change } });
    await expect(read()).rejects.toThrow();
  }
  expect(await stopDebug(target, initial.operationId)).toBe("revoked");
  expect((await read()).current).toBeNull();
});

it("keeps legacy one-step results and disallows the new disclosure for the old command", async () => {
  const offer = await inspectDebug(target, position);
  await expect(startDebug(target, offer, seriesDisclosures)).rejects.toThrow();
  const receipt = await startDebug(target, offer, disclosures);
  expect(cmd(1).type).toBe("start");
  const expected = { ...position, ...receipt };
  expect((await readDebug(target, expected, true)).current?.sample).toMatchObject({ before: 21, after: 42 });
  await expect(readDebug(target, { ...expected, stepCount: 2 }, true)).rejects.toThrow();
});

it("consumes a lost start reply once and binds recovery to the original window and receipt", async () => {
  const offer = await inspect();
  window.history.replaceState({}, "", "/?fleetFixture=debug-step&series=1&lostStep=1");
  await expect(startDebug(target, offer, seriesDisclosures)).rejects.toThrow();
  await expect(startDebug(target, offer, seriesDisclosures)).rejects.toThrow();
  const expected = { ...batch, targetDigest: offer.target.targetDigest };
  expect((await readDebug({ ...target, subscriptionId: "main2" }, expected, true)).current).toBeNull();
  expect((await readDebug(target, expected, true)).current?.sample).toMatchObject({ view: "debugSteps", stepCount: 4 });
  expect(invoke.mock.calls.filter(([, args]) => args.request.command.sample.command.type === "startSteps")).toHaveLength(1);
});
