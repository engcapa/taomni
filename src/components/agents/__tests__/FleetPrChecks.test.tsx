import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { parsePrChecks, validPr, type PrPage } from "../../../lib/orchestration/prChecks";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { prChecksFixture } from "../../../stubs/commands/orchestrationPrChecks";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const lang = getLocale();
const scope = {
  generation: "browser-stub-gen-1", runId: "run-billing-1", taskId: "T-141", repoId: "example/widget", prNumber: 9,
};
const request = { mode: "checks", ...scope };
const id = (name: string) => "fleet-pr-" + name;
const by = (name: string) => screen.getByTestId(id(name));
const ready = (name: string) => screen.findByTestId(id(name));
const query = (name: string) => screen.queryByTestId(id(name));
const fill = (name: string, value: string) => fireEvent.change(by(name), { target: { value } });
const click = (name: string) => fireEvent.click(by(name));
const calls = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command.startsWith("pr.") ? [args.request] : []);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&prChecks=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(lang);
  window.history.replaceState({}, "", url);
  vi.useRealTimers();
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  await ready("repository");
  fill("repository", scope.repoId);
  fill("number", "9");
}

it("only reads an exact watched PR, validates both pages and clears the local results", async () => {
  await open();
  for (const bad of ["/", ".", "org/..", "a/b/c", "a/. ", "org/" + "x".repeat(129)]) {
    fill("repository", bad);
    expect(by("repository")).toHaveAccessibleDescription(/owner\/name/);
    expect(by("read")).toBeDisabled();
  }
  fill("repository", scope.repoId);
  for (const bad of ["0", "09", "-1", "1.5", "10000000000"]) {
    fill("number", bad);
    expect(by("number")).toHaveAccessibleDescription(/positive PR number/);
    expect(by("read")).toBeDisabled();
  }
  expect(validPr(scope.repoId, "9999999999")).toBe(true);
  fill("number", "9");
  click("read");
  expect(await ready("status")).toHaveTextContent("Last complete poll");
  expect(by("head")).toHaveTextContent("a".repeat(40));
  expect(by("range")).toHaveTextContent("1–16 of 17");
  expect(by("totals")).toHaveTextContent("Passed 14 · Needs attention 1 · Pending 1 · Other 1");
  expect(by("reviews")).toHaveTextContent("Other commits 3");
  expect(by("list")).toHaveTextContent("Name withheld");
  expect(by("list")).not.toHaveTextContent("Windows CLI");
  expect(calls()).toHaveLength(1);
  expect(calls()[0].command).toBe("pr.watch");
  expect(calls()[0].params).toEqual(request);
  by("next").focus();
  click("next");
  expect(await ready("range")).toHaveTextContent("17–17 of 17");
  expect(by("list")).toHaveTextContent("Passed · Windows CLI · #117");
  expect(by("list")).not.toHaveTextContent("Matrix 1");
  expect(query("next")).toBeNull();
  expect(calls()[1].params).toEqual({ ...request, cursor: { ticket: expect.any(String), offset: 16 } });
  expect(by("read")).toHaveFocus();
  by("clear").focus();
  click("clear");
  expect(query("report")).toBeNull();
  expect(by("read")).toHaveFocus();
  expect(calls()).toHaveLength(2);
});

it("separates waiting, paused, failed, ended and unverified watch states from check outcomes", async () => {
  await open();
  for (const [number, status] of [["10", "Waiting for a complete poll"], ["11", "paused"], ["12", "failures · 2"], ["13", "ended"]]) {
    fill("number", number);
    expect(query("status")).toBeNull();
    click("read");
    expect(await ready("status")).toHaveTextContent(status);
    expect(query("report")).toBeNull();
  }
  fill("number", "14");
  click("read");
  expect(await ready("error")).toHaveTextContent("Could not verify");
  fill("number", "9");
  click("read");
  await ready("report");
  act(() => setLocale("zh-CN"));
  expect(by("reviews")).toHaveTextContent("本次提交的评审记录");
  expect(by("totals")).toHaveTextContent("通过 14 · 需处理 1");
  expect(by("list")).toHaveTextContent("已隐藏名称");
  fill("repository", "example/other");
  expect(query("report")).toBeNull();
});

it("discards the first page on a changed commit and recovers only with a new read", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&prChecks=changed");
  await open();
  click("read");
  await ready("next");
  click("next");
  expect(await ready("error")).toHaveTextContent("Check the repository");
  expect(query("report")).toBeNull();
  expect(query("head")).toBeNull();
  click("read");
  expect(await ready("range")).toHaveTextContent("1–16");
  expect(calls().at(-1).params).toEqual(request);
});

function intercept() {
  let reply: () => void = () => { throw new Error("missing request"); };
  invoke.mockImplementation((cmd, args) => {
    if (cmd === "orchestration_request" && args.request.command === "pr.watch") {
      const result = invokeOrchestration(cmd, args);
      return new Promise((resolve) => { reply = () => resolve(result); });
    }
    return invokeOrchestration(cmd, args);
  });
  return async () => { await act(async () => { reply(); }); };
}

it("withdraws a pending read on cancellation or editing back to the same target", async () => {
  await open();
  const finish = intercept();
  for (const invalidate of [
    () => click("clear"),
    () => { fill("number", "10"); fill("number", "9"); },
  ]) {
    click("read");
    expect(by("read")).toBeDisabled();
    invalidate();
    await finish();
    expect(query("report")).toBeNull();
    expect(query("error")).toBeNull();
  }
  expect(calls()).toHaveLength(2);
});

it("closes the old task tools and ignores a late observation after a generation change", async () => {
  await open();
  const finish = intercept();
  click("read");
  expect(by("read")).toBeDisabled();
  act(() => fleet.setState({ generation: "new" }));
  await finish();
  expect(screen.queryByTestId("fleet-tools-modal")).toBeNull();
  expect(query("report")).toBeNull();
  expect(query("error")).toBeNull();
  expect(calls()).toHaveLength(1);
});

it("rejects a pending observation after a Vault lock and keeps unlock empty", async () => {
  await open();
  const finish = intercept();
  click("read");
  expect(by("read")).toBeDisabled();
  act(() => vault.setState({ transitionPending: true, securityEpoch: 1 }));
  await finish();
  expect(calls()).toHaveLength(1);
  expect(query("report")).toBeNull();
  expect(query("error")).toBeNull();
  expect(query("read")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 2 }));
  expect(await ready("read")).toBeEnabled();
  expect(query("report")).toBeNull();
});

it("removes a live report when the window loses private access or the task revision changes", async () => {
  await open();
  click("read");
  await ready("report");
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map((v) => ({ ...v, revision: "2" })) })));
  expect(query("report")).toBeNull();
  click("read");
  await ready("report");
  act(() => fleet.setState({ capabilities: ["run.tools"] }));
  expect(query("report")).toBeNull();
  expect(query("read")).toBeNull();
});

it("expires a visible observation without scheduling a refresh", async () => {
  await open();
  vi.useFakeTimers();
  await act(async () => { click("read"); });
  expect(by("report")).toBeInTheDocument();
  act(() => { vi.advanceTimersByTime(30_000); });
  expect(query("report")).toBeNull();
  expect(by("error")).toHaveTextContent("expired");
  expect(calls()).toHaveLength(1);
});

function response(cursor?: { offset: number; ticket: string }) {
  const result = prChecksFixture({ ...request, ...(cursor && { cursor }) }, "req");
  if (!("result" in result)) throw new Error();
  return { ok: true, requestId: "req", seq: result.seq, result: result.result as PrPage };
}

it("rejects mismatched targets, metadata, category totals and untrusted check values", () => {
  const source = response();
  const mutate = (changes: Partial<PrPage>) => ({ ...source, result: { ...source.result, ...changes } });
  const data = source.result.report!;
  const change = (changes: Partial<typeof data>) => mutate({ report: { ...data, ...changes } });
  const badRow = (changes: Partial<typeof data.checks[number]>) =>
    change({ checks: [{ ...data.checks[0], ...changes }, ...data.checks.slice(1)] });
  for (const invalid of [
    { ...source, requestId: "wrong" }, { ...source, seq: "01" }, { ...source, next: "x" },
    mutate({ taskId: "other" }), mutate({ runId: "other" }), mutate({ generation: "other" }), mutate({ repoId: "a/b" }),
    mutate({ prNumber: 10 }), mutate({ status: "failed" }), mutate({ head: "bad" }), mutate({ failures: 2 }),
    change({ observedAtMs: Date.now() + 5000 }), change({ ticket: "bad" }), change({ expiresAtMs: 1 }),
    change({ offset: 16 }), change({ next: null }), change({ next: 15 }), change({ total: 16 }),
    change({ excluded: 1000 }), change({ issueComments: -1 }), change({ inlineComments: 1001 }),
    change({ checks: data.checks.slice(1) }), change({ reviews: { ...data.reviews, other: 1000 } }),
    change({ totals: { ...data.totals, attention: 0, passed: 15 } }),
    badRow({ name: "text\nnew" }), badRow({ name: "ghp_sample" }), badRow({ name: "http://example.test" }),
    badRow({ id: "102" }), badRow({ id: "18446744073709551616" }), badRow({ state: "toString" as "success" }),
  ]) expect(() => parsePrChecks(invalid, "req", scope)).toThrow();
  expect(parsePrChecks(source, "req", scope)).toEqual(source.result);
});

it("rejects mixed reports, reused identifiers and cross-page totals without retaining stale checks", async () => {
  const first = parsePrChecks(response(), "req", scope);
  const page = response({ ticket: first.report!.ticket, offset: 16 });
  const report = page.result.report!;
  for (const change of [
    { ticket: crypto.randomUUID() }, { issueComments: 9 }, { reviews: { ...report.reviews, approved: 0 } },
    { checks: [{ ...report.checks[0], id: "116" }] }, { checks: [{ ...report.checks[0], state: "failure" as const }] },
  ]) {
    const changed = { ...page, result: { ...page.result, report: { ...report, ...change } } };
    expect(() => parsePrChecks(changed, "req", scope, first)).toThrow();
  }
  await waitFor(() => expect(parsePrChecks(page, "req", scope, first).report!.checks).toHaveLength(17));
});

it("routes plain Enter to a single local read and never dispatches a watch mutation during composition", async () => {
  await open();
  const field = by("number");
  field.focus();
  for (const init of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { metaKey: true }, { ctrlKey: true }]) {
    fireEvent.keyDown(field, { key: "Enter", ...init });
  }
  expect(calls()).toHaveLength(0);
  fireEvent.keyDown(field, { key: "Enter" });
  await ready("report");
  expect(calls().map((v) => v.params)).toEqual([request]);
  expect(field).toHaveFocus();
});
