import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { directoryFixture } from "../../../stubs/commands/orchestrationSubscription";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = getLocale();
// Page rendering now waits for WebCrypto as well as the IPC response.
const pageWait = { timeout: 8000 };
const url = window.location.href;
const get = (name: string) => screen.getByTestId("fleet-directory-" + name);
const find = (name: string) => screen.queryByTestId("fleet-directory-" + name);
const click = (name: string) => fireEvent.click(get(name));
const status = (text: string) => waitFor(() => expect(get("access-state")).toHaveTextContent(text));
const path = (value: string) => fireEvent.change(get("path"), { target: { value } });
const send = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const sent = (name: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_workspace_job" && args.request.directoryScope?.type === name).map(([, args]) => args.request);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  setLocale("en");
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(original);
});

async function tools() {
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  await screen.findByTestId("fleet-directory-path");
}

async function open(mode = "ready") {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&directory=1" + (mode ? "&access=" + mode : ""));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await tools();
  if (mode) await status("This task can list eligible names");
}

async function folder() {
  path("docs");
  click("read");
  await screen.findByTestId("fleet-directory-rows", {}, pageWait);
  expect(get("rows")).toHaveTextContent("report.md");
}

async function review() {
  await folder();
  click("access-limit");
  return screen.findByTestId("confirm-dialog-message");
}

it("requires a complete unchanged page and an independent approval before limiting the task", async () => {
  await open();
  expect(sent("status")).toHaveLength(1);
  expect(sent("review")).toHaveLength(0);
  expect(get("access-limit")).toBeDisabled();
  expect(get("access-stop")).toBeEnabled();
  click("read");
  await screen.findByTestId("fleet-directory-rows", {}, pageWait);
  expect(get("summary")).toHaveTextContent("32 items");
  expect(get("access-limit")).toBeDisabled();
  expect(get("access-hint")).toHaveTextContent("larger folder is insufficient");
  click("next");
  await waitFor(() => expect(get("summary")).toHaveTextContent("Page 2"), pageWait);
  expect(get("access-limit")).toBeDisabled();
  const message = await review();
  expect(get("access-busy")).toHaveTextContent("Reviewing");
  expect(get("access-limit")).toHaveAttribute("aria-busy", "true");
  expect(get("read")).toBeDisabled();
  expect(get("path")).toBeDisabled();
  for (const text of ["run-billing-1", "disp-141", "T-141", "docs", "File · report.md",
    "Visible entries · 1", "Worker process are unaffected", "cannot restore"]) expect(message).toHaveTextContent(text);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(get("access-limit")).toHaveFocus());
  expect(get("access-notice")).toHaveTextContent("No change was submitted");
  expect(sent("apply")).toHaveLength(0);
  expect(sent("dismiss")).toHaveLength(1);
  expect(get("rows")).toHaveTextContent("report.md");
  click("access-limit");
  await screen.findByTestId("confirm-dialog-confirm");
  send();
  await status("Limited to one folder");
  expect(get("access-state")).toHaveTextContent("Reviewed entries · 1");
  expect(find("rows")).toBeNull();
  expect(find("access-limit")).toBeNull();
  expect(get("path")).toHaveFocus();
  expect(sent("apply")).toHaveLength(1);
  const proposal = sent("review")[1].directoryScope;
  expect(sent("apply")[0].directoryScope).toMatchObject({ ...proposal, type: "apply", confirmed: true });
  expect(proposal.choice).toMatchObject({ type: "restrict", entries: [{ name: "report.md", kind: "regular-file" }], path: "docs" });
  expect(JSON.stringify(fleet.getState())).not.toContain("report.md");
  path(".");
  click("read");
  expect(await screen.findByTestId("fleet-directory-error")).toHaveTextContent("Could not verify");
  expect(find("rows")).toBeNull();
  await folder();
  expect(get("summary")).toHaveTextContent("Page 1");
});

it("withdraws even with no active lease, independently of file metadata, and reads the terminal state after reopening", async () => {
  await open("no-lease");
  await folder();
  expect(get("access-hint")).toHaveTextContent("Could not verify a single original Worker");
  expect(get("access-limit")).toBeDisabled();
  click("access-stop");
  const question = await screen.findByTestId("confirm-dialog-message");
  expect(question).toHaveTextContent("Withdraw all directory listing access");
  expect(question).not.toHaveTextContent("report.md");
  send();
  await status("Listing access withdrawn");
  expect(get("path")).toBeDisabled();
  expect(get("read")).toBeDisabled();
  expect(find("rows")).toBeNull();
  expect(find("access-stop")).toBeNull();
  expect(get("access-refresh")).toHaveFocus();
  expect(sent("apply")[0].directoryScope.choice).toEqual({ type: "withdraw" });
  expect(JSON.stringify(sent("apply"))).not.toContain("report.md");
  expect(fleet.getState().tasks[0].requestedScope).toContain("fs.stat");
  fireEvent.click(screen.getByTestId("fleet-tools-close"));
  expect(find("access-state")).toBeNull();
  await tools();
  await status("Listing access withdrawn");
  expect(find("access-limit")).toBeNull();
  expect(get("read")).toBeDisabled();
  expect(sent("apply")).toHaveLength(1);
});

it("recognizes an empty approved inventory and permits subsequent full withdrawal only", async () => {
  await open();
  path("empty");
  fireEvent.compositionStart(get("path"));
  fireEvent.keyDown(get("path"), { key: "Enter" });
  expect(find("summary")).toBeNull();
  fireEvent.compositionEnd(get("path"));
  fireEvent.keyDown(get("path"), { key: "Enter" });
  await screen.findByTestId("fleet-directory-summary", {}, pageWait);
  expect(get("access-limit")).toBeEnabled();
  act(() => setLocale("zh-CN"));
  click("access-limit");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("可见项 · 0");
  send();
  await status("已核对的 0 个可见项");
  expect(get("read")).toBeEnabled();
  expect(find("access-limit")).toBeNull();
  click("access-stop");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("撤回本任务的全部列目录权限");
  send();
  await status("已撤回本任务");
  expect(get("read")).toBeDisabled();
  expect(sent("apply")).toHaveLength(2);
});

it.each(["lost", "replaced"])("requires manual status readback for a %s decision", async (mode) => {
  await open(mode);
  await review();
  send();
  await waitFor(() => expect(get("access-notice")).toHaveTextContent("No decision will be retried automatically"));
  expect(find("access-state")).toBeNull();
  expect(find("rows")).toBeNull();
  expect(get("read")).toBeDisabled();
  expect(sent("status")).toHaveLength(1);
  click("access-refresh");
  await status(mode === "lost" ? "Limited to one folder" : "This task can list");
  expect(sent("status")).toHaveLength(2);
  expect(sent("apply")).toHaveLength(1);
  expect(get("read")).toBeEnabled();
});

it.each(["agent", "vault", "window", "subscription", "dispatch", "revision", "scope", "run", "connection"])(
  "retires the displayed page and pending consent on a change to %s", async (field) => {
    await open();
    await review();
    act(() => {
      if (field === "vault") vault.setState({ transitionPending: true });
      if (field === "agent") fleet.setState({ tasks: fleet.getState().tasks.map((t) => ({ ...t, agentId: "Codex" })) });
      if (field === "window") fleet.setState({ windowLabel: "detached" });
      if (field === "subscription") fleet.setState({ subscriptionId: "another" });
      if (field === "connection") fleet.setState({ connected: false });
      if (field === "run") fleet.setState({ runs: fleet.getState().runs.map((run) => ({ ...run, state: "archived" })) });
      if (field === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((t) => ({ ...t, requestedScope: ["worktree:read"] })) });
      if (field === "dispatch") fleet.setState({ tasks: fleet.getState().tasks.map((t) => ({ ...t, activeDispatchId: "new" })) });
      if (field === "revision") fleet.setState({ tasks: fleet.getState().tasks.map((t) => ({ ...t, revision: "6" })) });
    });
    await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
    expect(find("rows")).toBeNull();
    expect(sent("apply")).toHaveLength(0);
  },
);

it("never replaces the original selection when a delayed review loses its window", async () => {
  await open();
  let release!: () => void;
  const waiting = new Promise<void>((done) => { release = done; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const value = await invokeOrchestration(cmd, args);
    if (cmd === "orchestration_workspace_job" && sent("review").length) await waiting;
    return value;
  });
  await folder();
  click("access-limit");
  await waitFor(() => expect(sent("review")).toHaveLength(1));
  expect(get("read")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-tools-close"));
  await act(async () => { release(); await waiting; });
  expect(find("rows")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await waitFor(() => expect(sent("dismiss")).toHaveLength(1));
  expect(sent("apply")).toHaveLength(0);
});

it("expires a pending decision without a hidden submission", async () => {
  await open();
  await review();
  const future = Date.now() + 61000;
  vi.spyOn(Date, "now").mockReturnValue(future);
  send();
  await waitFor(() => expect(get("access-notice")).toHaveTextContent("The review expired"));
  expect(find("rows")).toBeNull();
  expect(sent("apply")).toHaveLength(0);
  expect(sent("dismiss")).toHaveLength(1);
});

it("keeps the older directory-only capability independent of the new review envelope", async () => {
  await open("");
  await folder();
  expect(find("access")).toBeNull();
  expect(sent("status")).toHaveLength(0);
  expect(sent("review")).toHaveLength(0);
});

it("keeps the authorized listing across its own read event only after rechecking the original receipt", async () => {
  await open();
  await folder();
  const first = fleet.getState().subscriptionId;
  let release!: () => void;
  const paused = new Promise<void>((resolve) => { release = resolve; });
  let sync = false;
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const envelope = args?.request as { command?: string } | undefined;
    if (cmd === "orchestration_request" && envelope?.command === "events.since") {
      sync = true;
      return { ok: true, result: { events: [{ eventType: "fs.list_read", seq: "30" }] } };
    }
    const value = await invokeOrchestration(cmd, args);
    if (sync && cmd === "orchestration_workspace_job" && sent("status").length === 2) await paused;
    return value;
  });
  await act(async () => { await fleet.getState().syncEventsSince(); });
  await waitFor(() => expect(sent("status")).toHaveLength(2));
  expect(sync).toBe(true);
  expect(fleet.getState().connected).toBe(true);
  expect(fleet.getState().subscriptionId).not.toBe(first);
  expect(get("read")).toBeDisabled();
  expect(find("rows")).toBeNull();
  await act(async () => { release(); await paused; });
  await waitFor(() => expect(get("access-limit")).toBeEnabled());
  expect(get("path")).toHaveValue("docs");
  expect(get("rows")).toHaveTextContent("report.md");
  expect(sent("review")).toHaveLength(0);
  expect(invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_request"
    && args.request.params?.action === "fs.list")).toHaveLength(1);
});

it("discards the former page on a different permission receipt even with the same owner and dispatch", async () => {
  await open();
  await folder();
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const value = await invokeOrchestration<Record<string, unknown>>(cmd, args);
    if (cmd === "orchestration_workspace_job") return { ...value, mode: "withdrawn", receipt: "e".repeat(64), canRestrict: false };
    return value;
  });
  await act(async () => { await fleet.getState().refresh(); });
  await status("Listing access withdrawn");
  expect(find("rows")).toBeNull();
  expect(get("read")).toBeDisabled();
  expect(sent("apply")).toHaveLength(0);
});

it("does not offer a partial first page for restriction after seeing the next page", async () => {
  await open();
  click("read");
  await screen.findByTestId("fleet-directory-rows", {}, pageWait);
  click("next");
  await waitFor(() => expect(get("summary")).toHaveTextContent("Page 2"), pageWait);
  invoke.mockImplementationOnce(async (_: string, { request }) => {
    const reply = directoryFixture(request.params, request.requestId);
    return { ...reply, result: { ...reply.result, nextOffset: null } };
  });
  click("previous");
  await waitFor(() => expect(get("read")).toBeEnabled(), pageWait);
  expect(get("access-limit")).toBeDisabled();
  expect(find("rows")).toBeNull();
  expect(get("error")).toHaveTextContent("Could not verify");
  expect(get("access-stop")).toBeEnabled();
  expect(sent("review")).toHaveLength(0);
  expect(await review()).toHaveTextContent("Visible entries · 1");
});

it("checks the approved item count and single-page boundary while keeping withdrawal available", async () => {
  await open();
  await review();
  send();
  await status("Limited to one folder");
  expect(get("access-state")).toHaveTextContent("Reviewed entries · 1");
  for (const change of [{ entries: [] }, { entries: [{ name: "a", kind: "directory" }, { name: "b", kind: "directory" }] },
    { entries: directoryFixture({ runId: "run-billing-1", taskId: "T-141", dispatchId: "disp-141", path: "." }, "test").result!.entries,
      nextOffset: 32 }]) {
    invoke.mockImplementationOnce(async (_: string, { request }) => {
      const reply = directoryFixture(request.params, request.requestId);
      return { ...reply, result: { ...reply.result, ...change } };
    });
    click("read");
    await waitFor(() => expect(get("read")).toBeEnabled(), pageWait);
    expect(find("summary")).toBeNull();
    expect(find("rows")).toBeNull();
    expect(get("error")).toHaveTextContent("Could not verify");
    expect(get("access-stop")).toBeEnabled();
  }
  await folder();
  click("access-stop");
  await screen.findByTestId("confirm-dialog-confirm");
  send();
  await status("Listing access withdrawn");
  expect(sent("apply")).toHaveLength(2);
});

it("recovers from the browser sample's overlap, false end and wrong restricted count through manual reads", async () => {
  await open("continuity");
  const read = async (action: string) => {
    click(action);
    await waitFor(() => expect(get("read")).toBeEnabled(), pageWait);
  };
  await read("read");
  await read("next");
  expect(find("rows")).toBeNull();
  expect(get("error")).toHaveTextContent("Could not verify");
  await read("read");
  await read("next");
  expect(get("summary")).toHaveTextContent("Page 2");
  await read("previous");
  expect(find("rows")).toBeNull();
  expect(get("access-limit")).toBeDisabled();
  await read("read");
  await read("next");
  await read("previous");
  expect(get("summary")).toHaveTextContent("Page 1");
  expect(get("access-limit")).toBeDisabled();
  click("clear");
  await review();
  send();
  await status("Limited to one folder");
  await read("read");
  expect(find("summary")).toBeNull();
  expect(get("error")).toHaveTextContent("Could not verify");
  expect(get("access-stop")).toBeEnabled();
  await read("read");
  expect(get("rows")).toHaveTextContent("report.md");
  expect(sent("apply")).toHaveLength(1);
});
