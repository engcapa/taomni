import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  availablePages, decideDocument, documentHistory, reviewPage, withdrawDocument,
} from "../../../lib/orchestration/documentSession";
import { operationApi } from "../../../lib/orchestration/workerOperation";
import { documentOutline, localCapabilities } from "../../../lib/orchestration/localPlan";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-" + key);
const click = (key: string) => fireEvent.click(id(key));
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const command = "orchestration_browser_session";
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === command && args?.request?.command?.type === type).map(([, opts]) => opts.request);
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const first = "rust-slices";

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=public-document");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-web-page");
  expect(calls("openDocument")).toEqual([]);
}
async function review() {
  change("web-page", first);
  click("web-review");
  await screen.findByTestId("fleet-web-binding");
  expect(id("web-discard")).toHaveFocus();
}

it("only advertises a dedicated document task in a capable main window", () => {
  const settings = { publicDocuments: true, maxConcurrentSlots: 2, activeSlots: 0 };
  const context = { windowLabel: "main", ptyPresets: [], acpV2Peer: null,
    capabilities: localCapabilities(["run.plan", "git.list_branches"], "main", settings) };
  const plan: RunPlan = { projectId: "/repo", objective: "read", baseRef: "main", leadAgent: "Codex", workspaceAction: documentOutline };
  expect(planScope(plan, context)).toEqual(["worktree:read", documentOutline]);
  expect(localCapabilities([documentOutline], "main", { ...settings, publicDocuments: false })).toEqual([]);
  expect(localCapabilities([documentOutline], "detached", settings)).toEqual([]);
  for (const extra of [{ requestModel: true }, { requestBranches: true }, { allowWrite: true }, { requestPostgres: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const }, { leadAgent: "Taomni Built-in" }]) {
    expect(planScope({ ...plan, ...extra }, context)).toBeNull();
  }
  expect(planScope(plan, { ...context, windowLabel: "popout" })).toBeNull();
});

it("separates the plan permission from the one-page request", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Review chapters");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", documentOutline);
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(documentOutline);
  click("new-run-submit");
  await screen.findByTestId("fleet-approve-job");
  expect(id("plan-approve")).toBeDisabled();
  click("approve-job");
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, a]) => a?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", documentOutline]));
  expect(calls("openDocument")).toEqual([]);
  expect(calls("start")).toEqual([]);
});

it("shows the fixed URL and proxy before consent and supports IME-safe Escape", async () => {
  await open();
  expect(id("web-route-app")).toBeChecked();
  expect(id("web-review")).toBeDisabled();
  change("web-page", first);
  expect(id("web-url")).toHaveTextContent("https://doc.rust-lang.org/book/ch04-03-slices.html");
  click("web-route-manual");
  change("web-route-manual-url", "http://alice:example@proxy.invalid/");
  expect(id("web-review")).toBeDisabled();
  change("web-route-manual-url", "http://proxy.invalid:8080");
  await review();
  expect(id("web-confirm")).toBeDisabled();
  expect(id("web-page")).toBeDisabled();
  expect(id("web-binding")).toHaveTextContent("http://proxy.invalid:8080");
  expect(id("web-binding")).toHaveTextContent("disp-141");
  expect(calls("openDocument")[0].command).toEqual({ type: "openDocument", pageId: first,
    route: { mode: "custom", url: "http://proxy.invalid:8080" } });
  click("web-consent");
  fireEvent.keyDown(id("web-consent"), { key: "Escape", isComposing: true, keyCode: 229 });
  expect(id("web-confirm")).toBeEnabled();
  fireEvent.keyDown(id("web-discard"), { key: "Escape" });
  await screen.findByText(/Review discarded/);
  expect(id("web-page")).toHaveFocus();
  expect(id("web-page")).toHaveValue("");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  await review();
  expect(id("web-consent")).not.toBeChecked();
  act(() => setLocale("zh-CN"));
  expect(id("web-confirm")).toHaveTextContent("读取并交付一次");
});

it("sends only the approved token and withdraws an outline still waiting for the worker", async () => {
  await open();
  click("web-route-direct");
  await review();
  click("web-consent");
  click("web-confirm");
  await screen.findByText(/Outline ready/);
  expect(calls("start")).toEqual([{ ...binding, command: { type: "start", confirmed: true, review: expect.any(String),
    acknowledgePublicDocument: true } }]);
  expect(id("web-history")).not.toHaveTextContent("doc.rust-lang.org");
  expect(screen.queryByTestId("fleet-web-page")).toBeNull();
  click("web-stop");
  await screen.findByText(/Outline withdrawn/);
  expect(calls("cancel")[0].command.operationId).toHaveLength(36);
  expect(id("web-review")).toBeDisabled();
  click("web-refresh");
  await waitFor(() => expect(id("web-route-direct")).toBeChecked());
});

it("discards only the original task's review on dispatch switch and withdraws the view on lock", async () => {
  await open();
  await review();
  click("task-item-T-142");
  await waitFor(() => expect(id("web-history")).toHaveTextContent("No public pages"));
  expect(screen.queryByTestId("fleet-web-page")).toBeNull();
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map((task) =>
    task.id === "T-142" ? { ...task, slotHeld: true } : task) })));
  await waitFor(() => expect(id("web-page")).toHaveValue(""));
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0].taskId).toBe("T-141");
  await review();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-web-panel")).toBeNull();
  expect(calls("dismiss")).toHaveLength(2);
  expect(calls("dismiss")[1].taskId).toBe("T-142");
  expect(calls("start")).toEqual([]);
});

it("rejects a substituted URL and accepts a fresh review only after refresh", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=public-document&stalePage=1");
  await open();
  change("web-page", first);
  click("web-review");
  await screen.findByTestId("fleet-web-notice");
  expect(calls("dismiss")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-web-confirm")).toBeNull();
  expect(calls("start")).toEqual([]);
  expect(id("web-review")).toBeDisabled();
  window.history.replaceState({}, "", "/?fleetFixture=public-document");
  click("web-refresh");
  await waitFor(() => expect(id("web-page")).toBeEnabled());
  await review();
  expect(id("web-consent")).not.toBeChecked();
});

it("rejects extra fields, alternate proxy choices, expired decisions and mixed disclosure types", async () => {
  const { pages, route } = await availablePages(binding);
  const good = await reviewPage(binding, pages[0], route);
  for (const patch of [{ maxHeadings: 100 }, { userDataDir: "personal" }, { maxBytes: 0 }, { action: "llm.chat" },
    { page: pages[1] }, { cliSha256: "0".repeat(64) }, { version: "other" }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", ...good, target: { ...good.target, ...patch } });
    await expect(reviewPage(binding, pages[0], route)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "review", ...good, route: { mode: "direct" } });
  await expect(reviewPage(binding, pages[0], route)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, status: "documents", pages: [...pages].reverse(), route });
  await expect(availablePages(binding)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [], rawHtml: "never" });
  await expect(documentHistory(binding)).rejects.toThrow();
  expect(() => decideDocument(binding, { ...good, expiresAtMs: 10 }, true)).toThrow();
  await expect(withdrawDocument(binding, "invalid")).rejects.toThrow();
  const api = operationApi(command);
  await expect(api.decide(binding, good.review, true, false, "chat")).rejects.toThrow();
  await expect(api.decide(binding, good.review, true, false, "notes")).rejects.toThrow();
  await expect(api.decide(binding, good.review, true)).rejects.toThrow();
  expect(calls("start")).toEqual([]);
});
