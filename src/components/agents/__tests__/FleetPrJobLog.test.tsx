import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { parseJobLog, reviewJob, type LogReply } from "../../../lib/orchestration/prJobLog";
import { refreshPr, reviewPr } from "../../../lib/orchestration/prRefresh";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const lang = getLocale();
const scope = {
  generation: "browser-stub-gen-1", runId: "run-billing-1", taskId: "T-141", repoId: "example/widget", prNumber: 9,
};

const id = (name: string) => "fleet-pr-" + name;
const by = (name: string) => screen.getByTestId(id(name));
const ready = (name: string) => screen.findByTestId(id(name));
const query = (name: string) => screen.queryByTestId(id(name));
const fill = (name: string, value: string) => fireEvent.change(by(name), { target: { value } });
const click = (name: string) => fireEvent.click(by(name));
const calls = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command.startsWith("pr.") ? [args.request] : []);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&prChecks=1&prRefresh=1&jobs=1");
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

const manual = () => calls().map((req) => req.params.operation);
const fetches = () => manual().filter((item) => item?.type === "fetch");
const dialog = (name: string) => screen.findByTestId("confirm-dialog-" + name);
async function prepare(n = "9") {
  fill("number", n);
  click("manual-review");
  await ready("manual-target");
}
async function send() {
  by("manual-fetch").focus();
  click("manual-fetch");
  fireEvent.click(await dialog("confirm"));
}

const logId = (name: string) => "fleet-job-log-" + name;
const item = (name: string) => screen.getByTestId(logId(name));
const loaded = (name: string) => screen.findByTestId(logId(name));
const logCommands = () => manual().filter((op) => op.type === "log").map((op) => op.command);
const choose = (value: string) => fireEvent.change(item("select"), { target: { value } });

async function inspect(n = "9") {
  await open();
  await prepare(n);
  await send();
  await loaded("select");
}

async function approve() {
  fireEvent.click(item("review"));
  fireEvent.click(await dialog("confirm"));
}

it("offers only the current page’s failed jobs and requires an exact, dismissible second decision", async () => {
  await inspect();
  expect(item("review")).toBeDisabled();
  expect(item("select").children).toHaveLength(3);
  choose("302");
  fireEvent.click(item("review"));
  expect(await dialog("cancel")).toHaveFocus();
  for (const piece of ["example/widget", "PR 9", "a".repeat(40), "Check 302", "Run 204", "Job 305",
    "131072", "without the GitHub credential", "Settings proxy"]) {
    expect(await dialog("message")).toHaveTextContent(piece);
  }
  fireEvent.click(await dialog("cancel"));
  expect(await loaded("dismissed")).toHaveTextContent("No log was requested");
  expect(logCommands().map((c) => c.type)).toEqual(["review", "dismiss"]);
  expect(screen.queryByTestId(logId("result"))).toBeNull();
  expect(fetches()).toHaveLength(1);
  await approve();
  expect(await loaded("result")).toHaveTextContent("last 131072 bytes of 245701");
  expect(item("lines")).toHaveTextContent("Line 3 from end");
  expect(item("lines")).toHaveTextContent("Fixture compile failed");
  expect(item("lines")).toHaveTextContent("Fixture slow check");
  expect(item("result")).toHaveTextContent("Withheld 2");
  expect(logCommands().map((c) => c.type)).toEqual(["review", "dismiss", "review", "read"]);
  expect(logCommands()[1].review).not.toEqual(logCommands()[3].review);
  expect(logCommands()[3].confirmed).toBe(true);
  expect(JSON.stringify(fleet.getState())).not.toContain("Fixture compile failed");
  fireEvent.click(item("clear"));
  expect(screen.queryByTestId(logId("result"))).toBeNull();
  expect(item("review")).toHaveFocus();
  choose("303");
  await approve();
  expect(await loaded("result")).toHaveTextContent("Verified all 24 bytes");
  expect(item("result")).toHaveTextContent("No displayable diagnostic");
  expect(screen.queryByTestId(logId("lines"))).toBeNull();
  choose("302");
  expect(screen.queryByTestId(logId("result"))).toBeNull();
  click("next");
  await waitFor(() => expect(by("range")).toHaveTextContent("17–17"));
  expect(screen.queryByTestId(logId("select"))).toBeNull();
});

it("closes a stale or oversized log receipt instead of exposing any bytes", async () => {
  await inspect("23");
  choose("302");
  await approve();
  expect(await ready("manual-notice")).toHaveTextContent("job or its log could not be verified");
  expect(query("report")).toBeNull();
  expect(screen.queryByTestId(logId("result"))).toBeNull();
});

it("aborts an open log decision when the selected number or Vault changes", async () => {
  await inspect();
  choose("302");
  fireEvent.click(item("review"));
  await dialog("confirm");
  fill("number", "21");
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(screen.queryByTestId(logId("result"))).toBeNull();
  expect(manual().at(-1).type).toBe("stop");
  await prepare();
  await send();
  await loaded("select");
  choose("302");
  fireEvent.click(item("review"));
  await dialog("confirm");
  act(() => vault.setState({ transitionPending: true, securityEpoch: 2 }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(logCommands().some((v) => v.type === "read")).toBe(false);
  expect(query("manual")).toBeNull();
});

it("reports progress and cancels an outstanding range when the observation is withdrawn", async () => {
  await inspect();
  choose("302");
  let release: () => void = () => { throw new Error("no pending range"); };
  invoke.mockImplementation((cmd, args) => {
    const op = args?.request?.params?.operation;
    if (op?.type === "log" && op.command?.type === "read") {
      return new Promise((resolve) => {
        release = () => resolve({ ok: false, requestId: args.request.requestId, error: { messageKey: "cancelled" } });
      });
    }
    return invokeOrchestration(cmd, args);
  });
  await approve();
  expect(await loaded("progress")).toHaveTextContent("0 bytes received");
  await waitFor(() => expect(item("progress")).toHaveTextContent("1024 bytes received"));
  expect(item("progress")).toHaveTextContent("131072 requested bytes");
  expect(by("next")).toBeDisabled();
  expect(item("select")).toBeDisabled();
  click("manual-stop");
  await ready("manual-notice");
  expect(manual().at(-1).type).toBe("stop");
  await act(async () => { release(); });
  expect(query("report")).toBeNull();
  expect(screen.queryByTestId(logId("progress"))).toBeNull();
});

it("keeps direct jobs unavailable after capability withdrawal and localizes selected diagnostics", async () => {
  await inspect();
  act(() => setLocale("zh-CN"));
  choose("302");
  await approve();
  expect(await loaded("result")).toHaveTextContent("已隐藏 2 条");
  expect(item("lines")).toHaveTextContent("错误 · 倒数第 3 行");
  act(() => fleet.setState((s) => ({ capabilities: s.capabilities.filter((c) => c !== "pr.actionsTail") })));
  expect(screen.queryByTestId(logId("lines"))).toBeNull();
  expect(query("report")).toBeNull();
});

it("rejects unbound jobs, impossible ranges, duplicate line positions, extra fields and unsafe content", async () => {
  const view = await reviewPr(scope);
  const page = await refreshPr(view, view.route);
  const report = page.report!;
  const check = report.checks[1];
  const proof = await reviewJob(view, page, check, view.route);
  await expect(reviewJob(view, page, { ...check, id: "999" }, view.route)).rejects.toThrow();
  const row = { level: "error" as const, fromEnd: 2, text: "Fixture failed" };
  const result: LogReply = {
    status: "log", target: scope, ticket: view.ticket, head: view.head, review: proof.review, check: proof.check,
    job: proof.job, expiresAtMs: report.expiresAtMs,
    tail: { sourceBytes: "120", received: 120, partial: false, rows: [row], withheld: 0, omitted: 0 },
  };
  const patch = (change: Partial<LogReply["tail"]>) => ({ ...result, tail: { ...result.tail, ...change } });
  for (const bad of [
    { ...result, target: { ...scope, runId: "other" } }, { ...result, job: { ...proof.job, jobId: "999" } },
    { ...result, review: crypto.randomUUID() }, { ...result, head: "b".repeat(40) }, { ...result, url: "unexpected" },
    patch({ sourceBytes: "0120" }), patch({ received: 121 }), patch({ received: 131073 }), patch({ partial: true }),
    patch({ rows: [row, row] }), patch({ rows: [{ ...row, fromEnd: 121 }] }), patch({ omitted: 1 }),
    ...["token=secret", "<script>", "https://example.invalid", "a\u202eb", "abc\nerror", "Bearer value",
      "ghp_abcdefghijk", "A".repeat(33), "字".repeat(81)].map((text) => patch({ rows: [{ ...row, text }] })),
  ]) expect(() => parseJobLog(bad, page, proof)).toThrow();
  expect(() => parseJobLog(result, page, proof, report.expiresAtMs)).toThrow();
  expect(parseJobLog(result, page, proof).rows).toEqual([row]);
});
