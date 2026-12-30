import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  disclosures, inspectDebug, readDebug, startDebug, stopDebug, validQuestion, withdrawDebug,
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
  window.history.replaceState({}, "", "/?fleetFixture=debug-step");
  invoke.mockReset();
  session();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
  window.history.replaceState({}, "", old);
});

it("filters paths, indices and expressions before any IPC", async () => {
  expect(validQuestion({ ...position, relativePath: "examples/v1/total.public.c" })).toBe(true);
  for (const relativePath of ["x.c", "/tmp/demo.public.c", ".git/sample.public.c", "vendor/example.public.c",
    "../test.public.c", "src\\other.public.c", "x.public.cpp", "example.public.c\n", "nested/".repeat(17) + "f.public.c"]) {
    await expect(inspectDebug(target, { ...position, relativePath })).rejects.toThrow();
  }
  for (const line of [0, 1, 2, 4.5, NaN, 127]) await expect(inspectDebug(target, { ...position, line })).rejects.toThrow();
  for (const variable of ["$pc", "x+1", "x()", "x=3", "a".repeat(32), "x\n", "_special", "2", ""]) {
    await expect(inspectDebug(target, { ...position, variable })).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("accepts only the pinned program, source, full command set and original recipient", async () => {
  const good = await inspectDebug(target, position);
  for (const patch of [
    { taskId: "T-142" }, { dispatchId: "other" }, { generation: "old" }, { subscriptionId: "different" },
    { runId: "other" }, { agentId: "Codex" }, { extra: "raw script" }, { review: "opaque" },
    { expiresAtMs: Date.now() - 1 },
  ]) {
    invoke.mockResolvedValueOnce({ ...good, ...patch });
    await expect(inspectDebug(target, position)).rejects.toThrow();
  }
  for (const patch of [
    { debugger: "gdb" }, { timeoutMs: 90_000 }, { operations: good.target.operations.slice(0, 4) },
    { operations: [...good.target.operations].reverse() }, { source: { ...good.target.source, bytes: 8193 } },
    { localCount: 17 }, { nextLine: 6 }, { targetDigest: "a" }, { line: 5 }, { variable: "other" },
    { source: { ...good.target.source, sha256: undefined, path: "leak" } },
  ]) {
    invoke.mockResolvedValueOnce({ ...good, target: { ...good.target, ...patch } });
    await expect(inspectDebug(target, position)).rejects.toThrow();
  }
});

it("only an original unchanged offer with all six ordered acknowledgements can start one separate operation", async () => {
  const offer = await inspectDebug(target, position);
  for (const grant of [...disclosures.map((id) => disclosures.filter((a) => a !== id)), [...disclosures].reverse()]) {
    await expect(startDebug(target, offer, grant)).rejects.toThrow();
  }
  await expect(startDebug({ ...target, subscriptionId: "other" }, offer, disclosures)).rejects.toThrow();
  await expect(startDebug(target, { ...offer }, disclosures)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const receipt = await startDebug(target, offer, disclosures);
  expect(receipt.targetDigest).toBe(offer.target.targetDigest);
  const consent = invoke.mock.calls[1][1].request.command.sample.command;
  expect(consent).toEqual({ type: "start", review: offer.review, targetDigest: offer.target.targetDigest,
    sha256: offer.target.source.sha256, line: 4, variable: "total",
    ...Object.fromEntries(disclosures.map((id) => [id, true])) });
  await expect(startDebug(target, offer, disclosures)).rejects.toThrow();
  await expect(withdrawDebug(target, offer)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("withholds a mutated or withdrawn preview and consumes the decision before a lost reply", async () => {
  const first = await inspectDebug(target, position);
  first.target.source.bytes++;
  await expect(startDebug(target, first, disclosures)).rejects.toThrow();
  const second = await inspectDebug(target, position);
  await withdrawDebug(target, second);
  await expect(startDebug(target, second, disclosures)).rejects.toThrow();
  const last = await inspectDebug(target, position);
  window.history.replaceState({}, "", "/?fleetFixture=debug-step&lostStep");
  await expect(startDebug(target, last, disclosures)).rejects.toThrow();
  await expect(startDebug(target, last, disclosures)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(5);
  expect((await readDebug(target)).current?.state).toBe("ready");
});

it("matches the live row, decision, two lines, and both integer values before rendering any sample", async () => {
  const offer = await inspectDebug(target, position);
  const receipt = { ...position, ...await startDebug(target, offer, disclosures) };
  const page = await readDebug(target, receipt);
  const active = page.current!;
  expect(active.sample).toMatchObject({ line: 4, nextLine: 5, before: 21, after: 42 });
  await expect(readDebug(target, { ...receipt, targetDigest: "e".repeat(64) })).rejects.toThrow();
  await expect(readDebug(target, { ...receipt, variable: "other" })).rejects.toThrow();
  await expect(readDebug(target, { line: 7, variable: "total", targetDigest: receipt.targetDigest })).rejects.toThrow();
  const reply = { ...page, ...wire, subscriptionId: target.subscriptionId };
  for (const patch of [
    { items: [] }, { items: [...page.items, ...page.items] }, { items: [{ ...page.items[0], dispatchId: "other" }] },
    { items: [{ ...page.items[0], state: "revoked" }] }, { current: { ...active, state: "reading" } },
    { current: { ...active, pid: 12 } }, { current: null, details: "hidden" },
    { current: { ...active, expiresAtMs: active.expiresAtMs + 1 } },
  ]) {
    invoke.mockResolvedValueOnce({ ...reply, ...patch });
    await expect(readDebug(target, receipt)).rejects.toThrow();
  }
  for (const patch of [
    { operationId: crypto.randomUUID() }, { action: "dap.evaluate" }, { before: 2147483648 },
    { after: "42" }, { line: 0 }, { nextLine: 6 }, { variable: "$pc" }, { variable: "other" }, { line: 5, nextLine: 6 }, { locals: [] },
  ]) {
    invoke.mockResolvedValueOnce({ ...reply, current: { ...active, sample: { ...active.sample, ...patch } } });
    await expect(readDebug(target, receipt)).rejects.toThrow();
  }
  expect(await stopDebug(target, receipt.operationId)).toBe("revoked");
  const stopped = await readDebug(target);
  expect(stopped.current).toBeNull();
  expect(stopped.items[0].state).toBe("revoked");
});
