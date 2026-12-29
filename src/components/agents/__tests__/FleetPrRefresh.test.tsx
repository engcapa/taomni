import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { refreshPr, reviewPr, stopPr } from "../../../lib/orchestration/prRefresh";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { refreshFixture } from "../../../stubs/commands/orchestrationPrChecks";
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
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&prChecks=1&prRefresh=1");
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

it("reviews a local watch before the one remote approval and preserves the original route and head", async () => {
  await open();
  click("read");
  await ready("report");
  await prepare();
  expect(query("report")).toBeNull();
  expect(by("read")).toBeDisabled();
  expect(by("route-app")).toBeChecked();
  expect(by("manual-target")).toHaveTextContent("example/widget · #9 · " + "a".repeat(40));
  expect(by("manual-target")).toHaveTextContent("public data without signing in");
  expect(calls().at(-1).params).toEqual({ mode: "manual", target: scope, operation: { type: "review" } });
  click("route-manual");
  const address = by("route-manual-url");
  fill("route-manual-url", "http://name:secret@host");
  expect(address).toHaveAccessibleDescription(/without credentials/);
  expect(by("manual-fetch")).toBeDisabled();
  fireEvent.keyDown(address, { key: "Enter" });
  fill("route-manual-url", "socks5h://localhost:1080");
  expect(by("manual-fetch")).toBeEnabled();
  for (const init of [{ isComposing: true }, { repeat: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(address, { key: "Enter", ...init });
  }
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.keyDown(address, { key: "Enter" });
  expect(await dialog("cancel")).toHaveFocus();
  const proof = await dialog("message");
  for (const text of ["api.github.com", "example/widget", "#9", "a".repeat(40), "socks5h://localhost:1080"]) {
    expect(proof).toHaveTextContent(text);
  }
  fireEvent.click(await dialog("cancel"));
  await waitFor(() => expect(by("manual-fetch")).toBeEnabled());
  expect(fetches()).toHaveLength(0);
  click("route-direct");
  await send();
  expect(await ready("status")).toHaveTextContent("Manual observation");
  expect(by("list")).toHaveTextContent("Fixture build 1");
  expect(by("range")).toHaveTextContent("1–16 of 17");
  expect(fetches()).toEqual([{ type: "fetch", confirmed: true, head: "a".repeat(40), ticket: expect.any(String), route: { mode: "direct" } }]);
  click("next");
  expect(await ready("list")).toHaveTextContent("Fixture lint");
  expect(manual().at(-1)).toEqual({ type: "next", offset: 16, ticket: fetches()[0].ticket });
  expect(fetches()).toHaveLength(1);
  click("manual-stop");
  expect(await ready("manual-notice")).toHaveTextContent("Refresh cleared");
  expect(query("report")).toBeNull();
  expect(by("read")).toBeEnabled();
  await prepare();
  expect(by("route-direct")).toBeChecked();
  click("manual-stop");
  await ready("manual-notice");
  expect(calls().every((call) => call.command === "pr.watch" && ["manual", "checks"].includes(call.params.mode))).toBe(true);
  expect(JSON.stringify(fleet.getState())).not.toContain("Fixture lint");
});

it("distinguishes the shared retry delay, changed PR, missing proxy and mixed pages without a fallback", async () => {
  await open();
  fill("number", "20");
  click("manual-review");
  expect(await ready("manual-notice")).toHaveTextContent("GitHub requested a delay");
  expect(fetches()).toHaveLength(0);
  await prepare("21");
  await send();
  expect(await ready("manual-notice")).toHaveTextContent("changed or closed");
  expect(query("report")).toBeNull();
  await prepare("22");
  await send();
  expect(await ready("manual-notice")).toHaveTextContent("proxy is unavailable");
  expect(fetches().map((item) => item.route)).toEqual([{ mode: "settings" }, { mode: "settings" }]);
  await prepare("23");
  await send();
  await ready("next");
  click("next");
  expect(await ready("manual-notice")).toHaveTextContent("no longer valid");
  expect(query("report")).toBeNull();
  expect(query("head")).toBeNull();
  expect(fetches()).toHaveLength(3);
});

it("withdraws only the selected preview on Vault transition even with an open confirmation", async () => {
  await open();
  await prepare();
  click("manual-fetch");
  await dialog("confirm");
  act(() => vault.setState({ securityEpoch: 1, transitionPending: true }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(fetches()).toHaveLength(0);
  expect(manual().at(-1).type).toBe("stop");
  expect(query("manual")).toBeNull();
  act(() => vault.setState({ securityEpoch: 2, transitionPending: false }));
  expect(await ready("manual-review")).toBeEnabled();
  expect(query("manual-target")).toBeNull();
  expect(query("report")).toBeNull();
});

function hold(type: "review" | "fetch") {
  let finish: () => void = () => { throw new Error("Operation did not start"); };
  invoke.mockImplementation((cmd, args) => {
    const response = invokeOrchestration(cmd, args);
    if (cmd === "orchestration_request" && args.request.params?.operation?.type === type) {
      return new Promise((resolve) => { finish = () => { resolve(response); }; });
    }
    return response;
  });
  return async () => { await act(async () => { finish(); }); };
}

it("stops the original in-flight request, rejects its late result and permits an independent new review", async () => {
  await open();
  await prepare();
  const finish = hold("fetch");
  await send();
  expect(await ready("manual-progress")).toHaveTextContent("Reading checks");
  click("manual-stop");
  await ready("manual-notice");
  const stop = calls().at(-1).params;
  expect(stop.target).toEqual(scope);
  expect(stop.operation).toEqual({ type: "stop", ticket: fetches()[0].ticket });
  await prepare("21");
  await finish();
  expect(by("manual-target")).toHaveTextContent("#21");
  expect(query("report")).toBeNull();
});

it("discards a late review returned after the field was edited", async () => {
  await open();
  const finish = hold("review");
  click("manual-review");
  await ready("manual-progress");
  fill("number", "10");
  await finish();
  expect(query("manual-target")).toBeNull();
  expect(calls().at(-1).params).toEqual({ mode: "manual", target: scope, operation: { type: "stop", ticket: expect.any(String) } });
  expect(fetches()).toHaveLength(0);
});

it("expires a review before dispatch and a manual result without any scheduled network call", async () => {
  await open();
  await prepare();
  vi.useFakeTimers();
  // Reopen the review under the controlled clock.
  await act(async () => { click("manual-stop"); });
  await act(async () => { click("manual-review"); });
  act(() => { vi.advanceTimersByTime(61_000); });
  await act(async () => {});
  expect(by("manual-notice")).toHaveTextContent("expired");
  expect(fetches()).toHaveLength(0);
  await act(async () => { click("manual-review"); });
  await act(async () => { click("manual-fetch"); });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(by("report")).toBeInTheDocument();
  await act(async () => { vi.advanceTimersByTime(31_000); });
  expect(query("report")).toBeNull();
  expect(fetches()).toHaveLength(1);
});

it("hides the review on loss of private access and keeps its translations contextual", async () => {
  await open();
  act(() => setLocale("zh-CN"));
  await prepare();
  expect(by("manual-target")).toHaveTextContent("以未登录方式");
  expect(by("manual-target")).toHaveTextContent("手动读取 PR 的代理");
  act(() => fleet.setState({ capabilities: ["run.tools", "pr.checks"] }));
  expect(query("manual-review")).toBeNull();
  expect(query("manual-target")).toBeNull();
  expect(by("read")).toBeEnabled();
  expect(manual().at(-1).type).toBe("stop");
});

it("rejects forged credential, route, head, request identity and stop metadata", async () => {
  const source = refreshFixture({ mode: "manual", target: scope, operation: { type: "review" } }, "id") as {
    result: Record<string, unknown>;
  };
  for (const extra of [
    { authenticated: "true" }, { ticket: "x" }, { status: "manual" }, { head: "z".repeat(40) },
    { target: { ...scope, generation: "other" } }, { route: { mode: "direct", url: "bad" } },
    { route: { mode: "custom", url: "http://user:secret@host" } }, { expiresAtMs: Date.now() + 70_000 },
  ]) {
    invoke.mockImplementationOnce((_, args) => ({ ...source, requestId: args.request.requestId, result: { ...source.result, ...extra } }));
    await expect(reviewPr(scope)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(source);
  await expect(reviewPr(scope)).rejects.toThrow();
  const review = await reviewPr(scope);
  invoke.mockImplementationOnce((_, args) => ({ requestId: args.request.requestId, ok: true, seq: "1", result: {
    status: "stopped", target: { ...scope, runId: "other" }, ticket: review.ticket,
  } }));
  await expect(stopPr(review)).rejects.toThrow();
  await expect(refreshPr(review, { mode: "custom", url: "file:///local" })).rejects.toThrow();
});
