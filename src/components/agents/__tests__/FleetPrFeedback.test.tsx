import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { parseFeedback, type FeedbackEnvelope } from "../../../lib/orchestration/prFeedback";
import { readFeedback, refreshPr, reviewPr } from "../../../lib/orchestration/prRefresh";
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
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&prChecks=1&prRefresh=1&feedback=1");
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
  click("feedback-review");
  await ready("manual-target");
}
async function send() {
  by("manual-fetch").focus();
  click("manual-fetch");
  fireEvent.click(await dialog("confirm"));
}

it("separates count-only and feedback approvals and keeps the ordinary response private", async () => {
  await open();
  click("manual-review");
  await ready("manual-fetch");
  expect(query("feedback-consent")).toBeNull();
  await send();
  await ready("report");
  expect(query("feedback")).toBeNull();
  expect(fetches()[0]).not.toHaveProperty("feedback");
  click("manual-stop");
  await ready("manual-review");
  await prepare();
  expect(by("feedback-consent")).toHaveTextContent("short, filtered");
  click("manual-fetch");
  expect(await dialog("message")).toHaveTextContent("Discussion comments may refer to any commit");
  fireEvent.click(await dialog("cancel"));
  await waitFor(() => expect(by("manual-fetch")).toBeEnabled());
  expect(fetches()).toHaveLength(1);
  await send();
  await ready("feedback");
  expect(fetches()[1].feedback).toBe(true);
  expect(manual().map((op) => op.type)).toEqual(["review", "fetch", "stop", "reviewFeedback", "fetch"]);
  expect(query("feedback-list")).toBeNull();
});

it("verifies three distinct namespaces and pages without sending a second remote request", async () => {
  await open();
  await prepare();
  await send();
  await ready("feedback");
  click("reviews-open");
  const first = await ready("feedback-list");
  expect(first).toHaveTextContent("Please check the retry limit.");
  expect(first).toHaveTextContent("Current commit · Commented");
  expect(first).toHaveTextContent("Other commit or outdated line · Approved");
  expect(first).toHaveTextContent("current commit could not be confirmed");
  click("inline-open");
  expect(await ready("feedback-list")).toHaveTextContent("Keep the return value.");
  expect(by("feedback-list")).toHaveTextContent("withheld by the privacy filter");
  expect(by("feedback-list")).not.toHaveTextContent("retry limit");
  click("discussion-open");
  expect(await ready("feedback-range")).toHaveTextContent("1–8 of 9");
  expect(by("feedback-list")).toHaveTextContent("Whole PR");
  by("feedback-next").focus();
  click("feedback-next");
  expect(await ready("feedback-range")).toHaveTextContent("9–9 of 9");
  expect(by("feedback-list")).toHaveTextContent("Discussion note 9");
  expect(by("discussion-open")).toHaveFocus();
  expect(query("feedback-next")).toBeNull();
  expect(manual().filter((v) => v.type === "feedback").map((v) => [v.category, v.offset])).toEqual([
    ["reviews", 0], ["inline", 0], ["discussion", 0], ["discussion", 8],
  ]);
  expect(fetches()).toHaveLength(1);
  expect(JSON.stringify(fleet.getState())).not.toContain("Discussion note");
  act(() => setLocale("zh-CN"));
  expect(by("feedback-range")).toHaveTextContent("讨论区 · 9");
  expect(by("feedback-list")).toHaveTextContent("整个 PR");
  click("manual-stop");
  await ready("manual-notice");
  expect(query("feedback")).toBeNull();
});

it("withdraws the entire observation when the feedback page was switched to another commit", async () => {
  await open();
  await prepare("23");
  await send();
  await ready("discussion-open");
  click("discussion-open");
  await ready("feedback-next");
  click("feedback-next");
  expect(await ready("manual-notice")).toHaveTextContent("no longer valid");
  expect(query("report")).toBeNull();
  expect(query("feedback-list")).toBeNull();
  expect(manual().at(-1).type).toBe("stop");
});

it("withdraws a delayed local disclosure after locking the Vault", async () => {
  await open();
  await prepare();
  await send();
  await ready("feedback");
  let release: () => void = () => { throw new Error("no delayed request"); };
  invoke.mockImplementation((cmd, args) => {
    const result = invokeOrchestration(cmd, args);
    if (args?.request?.params?.operation?.type === "feedback") {
      return new Promise((resolve) => { release = () => resolve(result); });
    }
    return result;
  });
  click("reviews-open");
  expect(by("reviews-open")).toBeDisabled();
  act(() => vault.setState({ transitionPending: true, securityEpoch: 11 }));
  await act(async () => { release(); });
  expect(query("feedback")).toBeNull();
  expect(query("report")).toBeNull();
  expect(manual().at(-1).type).toBe("stop");
});

it("drops an open approval on feedback capability loss and does not promote an ordinary ticket", async () => {
  await open();
  await prepare();
  click("manual-fetch");
  await dialog("confirm");
  act(() => fleet.setState((s) => ({ capabilities: s.capabilities.filter((id) => id !== "pr.feedback") })));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(query("feedback-review")).toBeNull();
  expect(query("manual-target")).toBeNull();
  expect(fetches()).toHaveLength(0);
  expect(by("manual-review")).toBeEnabled();
  const view = await reviewPr(scope);
  const page = await refreshPr(view, view.route);
  await expect(readFeedback(view, page, "reviews")).rejects.toThrow();
});

async function sample() {
  const view = await reviewPr(scope, true);
  const page = await refreshPr(view, view.route);
  const { category, offset, total, next, rows } = await readFeedback(view, page, "reviews");
  if (!page.report) throw new Error();
  const result: FeedbackEnvelope = {
    status: "feedback", target: scope, ticket: view.ticket, head: view.head,
    observedAtMs: page.report.observedAtMs, expiresAtMs: page.report.expiresAtMs,
    feedback: { category, offset, total, next, rows },
  };
  return { page, result };
}

it("rejects extra metadata, dangerous text, unverified relationships, forged counts and stale tickets", async () => {
  const { page, result } = await sample();
  const view = result.feedback;
  const row = view.rows[0];
  const change = (patch: Partial<typeof view>) => ({ ...result, feedback: { ...view, ...patch } });
  const alter = (patch: Partial<typeof row>) => change({ rows: [{ ...row, ...patch }, view.rows[1]] });
  for (const bad of [
    { ...result, head: "f".repeat(40) }, { ...result, observedAtMs: 1 }, { ...result, ticket: crypto.randomUUID() },
    { ...result, target: { ...scope, generation: "new" } }, { ...result, user: "untrusted" },
    change({ category: "inline" }), change({ total: 1 }), change({ offset: 8 }), change({ next: 8 }),
    alter({ id: "201" }), alter({ id: "18446744073709551616" }), alter({ review: "approved" }),
    alter({ visibility: "withheld" }), alter({ relation: "previous" }), alter({ atMs: -1 }),
    ...["token=secret", "https://example.invalid", "javascript:run", "a\u202eb", "@login", "<img>",
      "Authorization: value", "text\rhidden", "a".repeat(33), "公".repeat(171)].map((text) => alter({ text })),
  ]) expect(() => parseFeedback(bad, page, "reviews")).toThrow();
  expect(() => parseFeedback(result, page, "reviews", undefined, result.expiresAtMs)).toThrow();
  expect(parseFeedback(result, page, "reviews").rows).toHaveLength(2);
});
