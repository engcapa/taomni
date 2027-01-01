import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicDirectory, publicProfile, publicProfiles } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=session-directory";
const endpoint = "orchestration_browser_session";
const id = (key: string) => screen.getByTestId("fleet-sessions-dir-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-sessions-dir-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-sessions-dir-" + key);
const requests = (type: string) => invoke.mock.calls
  .filter(([name, args]) => name === endpoint && args.request.profile?.request?.command.type === type)
  .map(([, args]) => args.request.profile.request);
const other = (key: string) => screen.getByTestId("fleet-" + key);
const source = (index: number) => "ca455ef4-b017-415d-a927-" + String(4000 - index).padStart(12, "0");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", path);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

async function open(extra = "") {
  window.history.replaceState({}, "", path + extra);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("open")).toBeEnabled());
}

function add(index: number, purpose: string) {
  input("source", source(index));
  expect(id("add")).toBeDisabled();
  input("purpose", purpose);
  expect(id("add")).toBeEnabled();
  click("add");
  expect(id("add")).toBeDisabled();
}

async function prepare() {
  click("open");
  expect(await shown("source")).toHaveFocus();
  add(0, "frontend");
  expect(id("preview")).toBeDisabled();
  click("older");
  await shown("newest");
  add(10, "api");
  expect(id("preview")).toBeEnabled();
}

async function preview() {
  await prepare();
  click("preview");
  await shown("review");
  expect(id("dismiss")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("one")).not.toBeChecked();
  expect(id("agree-1")).not.toBeChecked();
  expect(id("agree-2")).not.toBeChecked();
}

function agree() {
  click("agree-2");
  click("agree-1");
  expect(id("allow")).toBeDisabled();
  click("one");
  expect(id("allow")).toBeEnabled();
  click("allow");
}

it("requires the directory flag on the original main window and refuses combined or writable plans", () => {
  const settings = { publicDirectory: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const capabilities = localCapabilities(["run.plan"], "main", settings);
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities };
  const plan: RunPlan = { objective: "Select a public profile", projectId: "example", baseRef: "main",
    leadAgent: "Codex", workspaceAction: publicDirectory };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", publicDirectory]);
  expect(localCapabilities(["run.plan", publicDirectory], "other", settings)).not.toContain(publicDirectory);
  const old = localCapabilities(["run.plan", publicDirectory], "main",
    { ...settings, publicDirectory: false, publicProfile: true, publicProfiles: true });
  expect(canPlanLocal("Codex", old, publicDirectory)).toBe(false);
  for (const prior of [publicProfile, publicProfiles] as const) {
    expect(canPlanLocal("Codex", old, prior)).toBe(true);
    expect(planScope({ ...plan, workspaceAction: prior }, ctx)).toBeNull();
  }
  for (const patch of [
    { allowWrite: true }, { leadAgent: "unknown" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.search" as const },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ]) expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
});

it("keeps scope approval separate from choosing a session for the Worker", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Find one public profile by purpose");
  change("new-run-project", "example");
  change("new-run-scope", "edit");
  expect(other("request-job")).toBeDisabled();
  change("new-run-scope", "read");
  change("request-job", publicDirectory);
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(publicDirectory);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [[publicDirectory], ["worktree:read"], ["worktree:read", publicProfiles],
    ["worktree:read", publicProfile, publicDirectory]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", publicDirectory]));
  expect(requests("list")).toHaveLength(0);
  expect(requests("reviewDirectory")).toHaveLength(0);
});

it("requires both fields and protects missing, used and already selected entries across owner pages", async () => {
  await open();
  expect(requests("list")).toHaveLength(0);
  click("open");
  await shown("source");
  const options = within(id("source")).getAllByRole("option");
  expect(options).toHaveLength(11);
  expect(options[2]).toBeDisabled();
  expect(options[3]).toBeDisabled();
  expect(id("source")).toHaveValue("");
  expect(id("purpose")).toHaveValue("");
  expect(id("add")).toBeDisabled();
  add(0, "frontend");
  expect(options[1]).toBeDisabled();
  expect(within(id("purpose")).getByRole("option", { name: "Frontend" })).toBeDisabled();
  click("older");
  await shown("newest");
  expect(id("selected")).toHaveTextContent("River UI");
  add(10, "api");
  click("newest");
  await shown("older");
  expect(id("selected")).toHaveTextContent("Hill API");
  expect(requests("list").map((r) => r.command.after)).toEqual([null, source(9), null]);
  click("remove-1");
  expect(id("selected")).not.toHaveTextContent("River UI");
  expect(id("preview")).toBeDisabled();
  expect(within(id("purpose")).getByRole("option", { name: "Frontend" })).toBeEnabled();
  click("dismiss");
  expect(id("open")).toHaveFocus();
  expect(requests("startDirectory")).toHaveLength(0);
});

it("checks all eight categories separately and returns focus without interpreting composition as cancellation", async () => {
  await open();
  click("open");
  await shown("source");
  const roles = ["frontend", "api", "docs", "admin", "preview", "testing", "monitoring", "sandbox"];
  roles.forEach((purpose, i) => add(i === 0 ? 0 : i + 2, purpose));
  expect(id("source")).toBeDisabled();
  expect(id("purpose")).toBeDisabled();
  expect(id("preview")).toHaveFocus();
  click("preview");
  await shown("review");
  click("one");
  for (let n = 1; n <= 8; n++) {
    expect(id("allow")).toBeDisabled();
    click("agree-" + n);
  }
  expect(id("allow")).toBeEnabled();
  click("agree-3");
  expect(id("allow")).toBeDisabled();
  for (const modifier of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("agree-2"), { key: "Escape", ...modifier });
    expect(id("agree-8")).toBeChecked();
  }
  fireEvent.keyDown(id("agree-2"), { key: "Escape" });
  expect(await shown("open")).toHaveFocus();
  expect(absent("review")).toBeNull();
  expect(requests("startDirectory")).toHaveLength(0);
});

it("keeps the exact recipient and source visible in two languages and verifies consent before each launch", async () => {
  await open();
  await preview();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  expect(id("review")).toHaveTextContent(source(10));
  expect(id("review")).toHaveTextContent("Browser · Development only · No credentials");
  expect(id("review")).not.toHaveTextContent("127.0.0.1");
  act(() => setLocale("zh-CN"));
  expect(id("review")).toHaveTextContent("前端");
  expect(id("scope")).toHaveTextContent("模型提供商");
  expect(id("review")).toHaveTextContent("Hill API");
  expect(id("allow")).toHaveTextContent("允许任选一个");
  act(() => setLocale("en"));
  agree();
  await shown("revoke");
  expect(id("refresh")).toHaveFocus();
  expect(id("history")).toHaveTextContent("The Worker can browse purposes");
  expect(id("history")).toHaveTextContent("decision · 0");
  expect(id("open")).toBeDisabled();
  expect(requests("check").length).toBeGreaterThanOrEqual(1);
  expect(requests("startDirectory")).toHaveLength(1);
  expect(requests("startDirectory")[0].command).toEqual({ type: "startDirectory", confirmed: true, singleChoice: true,
    review: expect.stringMatching(/^[a-f0-9-]{36}$/), previewDigest: expect.stringMatching(/^[a-f0-9]{64}$/),
    approved: [{ profileOperationId: source(0), purpose: "frontend", publicNameOnly: true },
      { profileOperationId: source(10), purpose: "api", publicNameOnly: true }],
  });
  expect(JSON.stringify(requests("startDirectory"))).not.toMatch(/River|Hill|127\.0\.0\.1|sessionId|vault:/);
  expect(requests("startNames")).toHaveLength(0);
  expect(requests("start")).toHaveLength(0);
});

it("makes one page release and the irreversible name decision visibly different", async () => {
  await open("&dirPage=1");
  await preview();
  agree();
  await shown("revoke");
  expect(id("history")).toHaveTextContent("decision · 1");
  expect(id("history")).not.toHaveTextContent("River UI");
  expect(id("history")).not.toHaveTextContent("Hill API");
  click("revoke");
  await waitFor(() => expect(id("open")).toBeEnabled());
  expect(id("history")).toHaveTextContent("Access withdrawn");
  expect(id("history")).toHaveTextContent("decision · 1");
  expect(requests("cancel")).toHaveLength(1);
});

it("does not offer a second withdrawal after name consumption", async () => {
  await open("&dirConsumed=1");
  await preview();
  agree();
  await waitFor(() => expect(id("history")).toHaveTextContent("One name released"));
  expect(id("open")).toBeEnabled();
  expect(absent("revoke")).toBeNull();
});

it("allows an exact withdrawal when individual page receipts cannot be checked", async () => {
  await open("&dirUnknownPages=1");
  await preview();
  agree();
  await shown("revoke");
  expect(id("history")).toHaveTextContent("could not be verified");
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
  expect(requests("cancel")[0].command.operationId).toMatch(/^[a-f0-9-]{36}$/);
});

it("requires manual history recheck after a lost approval or withdrawal without submitting either twice", async () => {
  await open("&dirLost=1&dirRevokeLost=1");
  await preview();
  agree();
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(absent("history")).toBeNull();
  expect(id("open")).toBeDisabled();
  click("refresh");
  await shown("revoke");
  click("revoke");
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(absent("history")).toBeNull();
  click("refresh");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
  expect(requests("cancel")).toHaveLength(1);
  expect(requests("startDirectory")).toHaveLength(1);
});

it("clears a stale source and never starts when a recheck no longer matches", async () => {
  await open("&dirChanged=1");
  await preview();
  agree();
  expect(await shown("notice")).toHaveTextContent("authorization changed");
  expect(absent("review")).toBeNull();
  expect(absent("one")).toBeNull();
  expect(requests("startDirectory")).toHaveLength(0);
});

it("discards an out-of-order directory before displaying any reviewed labels", async () => {
  await open("&dirCorrupt=1");
  await prepare();
  click("preview");
  expect(await shown("notice")).toHaveTextContent("authorization changed");
  expect(absent("review")).toBeNull();
  expect(id("open")).toHaveFocus();
});

it("supports a list without eligible decisions and closes without authorizing", async () => {
  await open("&dirEmpty=1");
  click("open");
  expect(await shown("empty")).toHaveTextContent("No approved development");
  expect(absent("source")).toBeNull();
  expect(id("preview")).toBeDisabled();
  click("dismiss");
  expect(id("open")).toHaveFocus();
});

it("withdraws an unsubmitted offer across a batched revoke and regrant of the original permission", async () => {
  await open();
  await preview();
  click("agree-1");
  const capabilities = fleet.getState().capabilities;
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((item) => item !== publicDirectory) });
    fleet.setState({ capabilities });
  });
  expect(absent("review")).toBeNull();
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("startDirectory")).toHaveLength(0);
});

it("switching tasks never reuses a selection and Vault lock masks the next task", async () => {
  await open();
  await preview();
  click("agree-1");
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(id("open")).toBeEnabled());
  expect(absent("review")).toBeNull();
  await preview();
  expect(id("recipient")).toHaveTextContent("Task T-142");
  expect(id("agree-1")).not.toBeChecked();
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  expect(screen.queryByTestId("fleet-sessions-dir")).toBeNull();
  expect(requests("startDirectory")).toHaveLength(0);
});

it("expires the review before a late owner can accept it", async () => {
  await open("&dirShort=1");
  await preview();
  click("one");
  expect(await screen.findByTestId("fleet-sessions-dir-notice", {}, { timeout: 4500 })).toHaveTextContent("review expired");
  expect(absent("review")).toBeNull();
  expect(requests("startDirectory")).toHaveLength(0);
}, 7000);


function interruptDirectory(cause: string) {
  if (cause === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (cause === "vault") {
    const before = vault.getState();
    vault.setState({ state: "locked", requiresUnlock: true });
    vault.setState(before, true);
  } else {
    const before = fleet.getState();
    if (cause === "subscription") fleet.setState({ subscriptionId: "other" });
    if (cause === "permission") fleet.setState({ capabilities: before.capabilities.filter((c) => c !== publicDirectory) });
    if (cause === "run") fleet.setState({ runs: [] });
    if (cause === "window") fleet.setState({ windowLabel: "detached" });
    fleet.setState(before, true);
  }
}

it.each(["hidden", "subscription", "permission", "vault", "run", "window"])(
  "requires fresh directory history before withdrawal after transient %s loss", async (cause) => {
    await open("&dirPage=1");
    await preview();
    agree();
    const stale = await shown("revoke");
    const count = requests("history").length;
    act(() => {
      interruptDirectory(cause);
      stale.click();
    });
    expect(requests("cancel")).toHaveLength(0);
    expect(absent("history")).toBeNull();
    expect(absent("revoke")).toBeNull();
    expect(id("open")).toBeDisabled();
    expect(requests("history")).toHaveLength(count);
    click("refresh");
    await shown("revoke");
    expect(id("history")).toHaveTextContent("decision · 1");
    click("revoke");
    await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
    expect(requests("cancel")).toHaveLength(1);
  }
);

it.each(["history", "startDirectory", "cancel"])(
  "discards late %s readback across a transient owner change and never submits twice", async (command) => {
    await open("&dirPage=1");
    if (command !== "history") await preview();
    if (command === "cancel") {
      agree();
      await shown("revoke");
    }
    const prior = requests(command).length;
    let finish!: () => void;
    const paused = new Promise<void>((resolve) => { finish = resolve; });
    invoke.mockImplementation(async (name, args) => {
      const value = await invokeOrchestration(name, args);
      if (name === endpoint && args.request.profile?.request?.command.type === command) await paused;
      return value;
    });
    if (command === "history") click("refresh");
    else if (command === "cancel") click("revoke");
    else agree();
    await waitFor(() => expect(requests(command).length).toBe(prior + 1));
    act(() => interruptDirectory("subscription"));
    expect(absent("review")).toBeNull();
    expect(absent("history")).toBeNull();
    if (command !== "history") {
      expect(id("refresh")).toBeDisabled();
      expect(id("notice")).toHaveTextContent("The result is uncertain");
    }
    await act(async () => { finish(); });
    expect(requests(command)).toHaveLength(prior + 1);
    expect(id("open")).toBeDisabled();
    expect(absent("history")).toBeNull();
    expect(absent("revoke")).toBeNull();
    expect(id("refresh")).toBeEnabled();
    click("refresh");
    if (command === "startDirectory") await shown("revoke");
    else await waitFor(() => expect(id("open")).toBeEnabled());
    expect(requests("cancel")).toHaveLength(command === "cancel" ? 1 : 0);
    expect(requests("startDirectory")).toHaveLength(command === "history" ? 0 : 1);
  }
);

it("requires an exact grant expiry and accepts a completed cancellation after a pending reply", async () => {
  await open("&dirAckDrift=1&dirPage=1");
  await preview();
  agree();
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(absent("history")).toBeNull();
  expect(absent("revoke")).toBeNull();
  expect(id("open")).toBeDisabled();
  click("refresh");
  await shown("revoke");
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
  expect(requests("startDirectory")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it.each(["startedAtMs", "expiresAtMs", "state"])(
  "blocks withdrawal success after a contradictory %s receipt", async (field) => {
    await open("&dirPage=1");
    await preview();
    agree();
    await shown("revoke");
    invoke.mockImplementation(async (name, args) => {
      const value = await invokeOrchestration(name, args);
      if (name === endpoint && args.request.profile?.request?.command.type === "history") {
        const row = (value as { items: Record<string, unknown>[] }).items[0];
        if (row.state === "revoked") row[field] = field === "state" ? "consumed" : Number(row[field]) - 1;
      }
      return value;
    });
    click("revoke");
    expect(await shown("notice")).toHaveTextContent("The result is uncertain");
    expect(absent("history")).toBeNull();
    expect(absent("revoke")).toBeNull();
    expect(id("open")).toBeDisabled();
    invoke.mockImplementation(invokeOrchestration);
    click("refresh");
    await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
    expect(requests("cancel")).toHaveLength(1);
  }
);
