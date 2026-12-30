import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, hbaseAction, oracleAction, hbaseFlagsAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { hbaseFlagsExample as example } from "../../../stubs/commands/orchestrationHbaseFlags";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalLocale = getLocale();
const originalUrl = location.href;
const item = (name: string) => screen.getByTestId("fleet-" + name);
const control = (name: string) => item("hbase-flags-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-hbase-flags-" + name);
const press = (name: string) => fireEvent.click(control(name));
const change = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const calls = (kind: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_database_session" && args.request.command.type === kind).map(([, args]) => args.request.command);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  setLocale(originalLocale);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", originalUrl);
});

async function open(scenario = "", second = false) {
  window.history.replaceState({}, "", "/?fleetFixture=hbase-flags" + (scenario ? "&hbSet" + scenario + "=1" : ""));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  if (scenario === "History") await screen.findByTestId("fleet-hbase-flags-notice");
  else await waitFor(() => expect(control(second && scenario !== "Consumed" ? "cancel" : "list")).toBeEnabled());
}

async function select() {
  press("list");
  expect(await screen.findByTestId("fleet-db-target")).toHaveFocus();
  expect(control("review")).toBeDisabled();
  change("db-target", example.targetRef);
  expect(control("review")).toBeEnabled();
}

async function prepare(scenario = "") {
  await open(scenario);
  await select();
  press("review");
  await screen.findByTestId("fleet-hbase-flags-recipient");
  expect(control("dismiss")).toHaveFocus();
  expect(control("role")).not.toBeChecked();
  expect(control("projection")).not.toBeChecked();
  expect(control("start")).toBeDisabled();
}

function authorize() {
  press("role");
  expect(control("start")).toBeDisabled();
  press("projection");
  expect(control("start")).toBeEnabled();
}

it("plans the independent public group separately from the old single-cell action", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check the public status group");
  fireEvent.click(item("request-postgres"));
  expect(item("request-hbase-flags")).toBeDisabled();
  fireEvent.click(item("request-postgres"));
  fireEvent.click(item("request-hbase-flags"));
  expect(item("request-postgres")).toBeDisabled();
  expect(item("request-hbase-flag")).toBeDisabled();
  expect(item("new-run-scope")).toBeDisabled();
  expect(item("plan-scope")).toHaveTextContent(hbaseFlagsAction);
  fireEvent.click(item("new-run-submit"));
  const approval = await screen.findByTestId("fleet-approve-hbase-flags");
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(item("plan-approve")).toBeDisabled();
  for (const old of [databaseAction, hbaseAction, oracleAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approval);
  fireEvent.click(item("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", hbaseFlagsAction]));
  expect(calls("review")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});


it("shows every registered row and identity before and after the owner review", async () => {
  await open();
  await select();
  const p = example.hbaseFlags;
  function verify() {
    const identity = control("identity");
    for (const value of ["hb_watch@flags.invalid:9443", "public_qa:flags_demo", "pub:enabled", p.serviceId, p.clusterId,
      p.principalSha256, p.certificateSha256, p.tokenSha256, p.rootSha256, example.scopeSha256, example.targetRef]) {
      expect(identity).toHaveTextContent(value);
    }
    const rows = control("order").querySelectorAll("li");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("Row flag_alpha → shared name status_build");
    expect(rows[1]).toHaveTextContent("Row flag_beta → shared name status_tests");
    expect(identity).toHaveTextContent("different moments");
  }
  verify();
  fireEvent.click(item("db-route-direct"));
  press("review");
  await screen.findByTestId("fleet-hbase-flags-role");
  verify();
  expect(control("recipient")).toHaveTextContent("Claude Code");
  expect(control("recipient")).toHaveTextContent("disp-141");
  expect(calls("review")[0]).toMatchObject({ type: "review", route: { mode: "direct" },
    targetRef: example.targetRef, flagsOwner: fleet.getState().subscriptionId });
  expect(calls("review")[0]).not.toHaveProperty("row");
  expect(calls("bindHbaseReader")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it("binds both decisions to every ordered mapping and keeps the history free of data", async () => {
  await prepare();
  act(() => setLocale("zh-CN"));
  expect(item("hbase-flags")).toHaveTextContent("整列只有公开开关");
  expect(control("identity")).toHaveTextContent("原 HBase 集群标识");
  expect(control("order")).toHaveTextContent("行键 flag_beta → 共享名称 status_tests");
  expect(control("recipient")).toHaveTextContent("仅限 Claude Code 领取一次");
  authorize();
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("权限核验失败"));
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgeFlags: {
    confirmed: true, publicFlagsOnly: true, useVaultServiceToken: true, serviceSideLogin: true, independentReads: true,
    flagsOwner: fleet.getState().subscriptionId, targetRef: example.targetRef, scopeSha256: example.scopeSha256,
    hbaseFlags: example.hbaseFlags,
  } }]);
  for (const hidden of ["flag_alpha", "status_tests", "flags.invalid", "hb_watch", "public_qa", "flags_demo",
    example.hbaseFlags.serviceId, example.hbaseFlags.tokenSha256, example.targetRef, example.scopeSha256]) {
    expect(control("history")).not.toHaveTextContent(hidden);
    expect(JSON.stringify(fleet.getState())).not.toContain(hidden);
  }
});
it("accepts Escape only outside composition and loses all previous choices", async () => {
  await prepare();
  authorize();
  fireEvent.keyDown(control("dismiss"), { key: "Escape", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(control("dismiss"), { key: "Escape", repeat: true });
  expect(control("start")).toBeEnabled();
  fireEvent.keyDown(control("dismiss"), { key: "Escape" });
  await waitFor(() => expect(control("list")).toHaveFocus());
  await select();
  fireEvent.click(item("db-route-direct"));
  press("review");
  await screen.findByTestId("fleet-hbase-flags-role");
  expect(control("role")).not.toBeChecked();
  expect(control("projection")).not.toBeChecked();
  expect(calls("review")[1].route).toEqual({ mode: "direct" });
  expect(calls("start")).toHaveLength(0);
});


it.each(["Changed", "Root", "Token", "Service", "Principal", "Cluster", "Table", "Namespace", "Key", "Name", "Order",
  "Count", "Scope", "Host"])("discards any changed assignment before the release (%s)", async (scenario) => {
  await open(scenario);
  await select();
  press("review");
  await waitFor(() => expect(control("notice")).toHaveTextContent("could not be verified"));
  expect(absent("recipient")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});
it("discards a late review for the previous selection and keeps the replacement unopened", async () => {
  await open();
  await select();
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_database_session" && args.request.command.type === "review") await gate;
    return invokeOrchestration(cmd, args);
  });
  press("review");
  expect(control("review")).toBeDisabled();
  press("dismiss");
  await act(async () => resume());
  await waitFor(() => expect(calls("dismiss")).toHaveLength(1));
  expect(absent("role")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("loses both decisions across batched owner, grant, revision, run and Vault changes", async () => {
  await open();
  for (const cause of ["owner", "grant", "task", "dispatch", "role", "vault", "slot", "run"]) {
    await select();
    press("review");
    await screen.findByTestId("fleet-hbase-flags-role");
    authorize();
    const before = fleet.getState();
    const secure = vault.getState();
    act(() => {
      if (cause === "owner") fleet.setState({ subscriptionId: "replacement" });
      if (cause === "grant") fleet.setState({ capabilities: ["run.plan", "hbase.flag"] });
      if (cause === "run") fleet.setState({ runs: before.runs.map((row) => ({ ...row, state: "frozen" as const })) });
      if (cause === "vault") vault.setState({ transitionPending: true });
      if (["task", "dispatch", "role", "slot"].includes(cause)) {
        const patch = cause === "task" ? { revision: "99" } : cause === "dispatch" ? { activeDispatchId: "other" }
          : cause === "role" ? { requestedScope: ["worktree:read", databaseAction] } : { slotHeld: false };
        fleet.setState({ tasks: before.tasks.map((task) => task.id === "T-141" ? { ...task, ...patch } : task) });
      }
      vault.setState(secure, true);
      fleet.setState(before, true);
    });
    await waitFor(() => expect(absent("role")).toBeNull());
    expect(calls("start")).toHaveLength(0);
    await waitFor(() => expect(control("list")).toBeEnabled());
  }
}, 15000);

it("blocks new reviews on unknown history until a manual read succeeds", async () => {
  await open("History");
  expect(control("notice")).toHaveTextContent("History is unavailable");
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  expect(calls("list")).toHaveLength(0);
});

it("requires an authoritative receipt after a lost opening and never resends", async () => {
  await prepare("Lost");
  authorize();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("decision could not be confirmed"));
  expect(control("refresh")).toHaveFocus();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("No result is available"));
  expect(calls("start")).toHaveLength(1);
});

it("withdraws only the original ready operation", async () => {
  await open("", true);
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  expect(control("list")).toBeDisabled();
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922" }]);
  expect(absent("cancel")).toBeNull();
});

it("does not claim that an unconfirmed read was cancelled", async () => {
  await open("Reading", true);
  expect(control("cancel")).toHaveTextContent("Cancel read");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("No result is available"));
  expect(control("history")).not.toHaveTextContent("Access ended");
  expect(absent("cancel")).toBeNull();
});

it("refreshes a lost revocation receipt and never repeats the withdrawal", async () => {
  await open("CancelLost", true);
  press("cancel");
  await waitFor(() => expect(control("notice")).toHaveTextContent("decision could not be confirmed"));
  expect(absent("cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toHaveLength(1);
});

it("does not interpret spent pickup as proven delivery", async () => {
  await open("Consumed", true);
  expect(control("history")).toHaveTextContent("cannot be confirmed or repeated");
  expect(absent("cancel")).toBeNull();
});

async function enroll(scenario = "Setup") {
  await open(scenario);
  await select();
  press("review");
  await screen.findByTestId("fleet-hbase-flags-token");
  expect(control("dismiss")).toHaveFocus();
  expect(control("bind")).toBeDisabled();
  expect(control("token")).toHaveAttribute("type", "password");
  expect(control("token")).toHaveAttribute("autocomplete", "new-password");
  expect(absent("role")).toBeNull();
  expect(absent("start")).toBeNull();
}


async function enterToken(value = "a".repeat(64)) {
  change("hbase-flags-token", value);
  await waitFor(() => expect(control("bind-confirm")).toBeEnabled());
  expect(control("format")).toHaveTextContent("Fingerprint matches");
  expect(control("bind-confirm")).not.toBeChecked();
  press("bind-confirm");
  expect(control("bind")).toBeEnabled();
}

it("verifies the token locally and clears consent whenever the input changes", async () => {
  await enroll();
  change("hbase-flags-token", "not-a-token");
  expect(control("token")).toHaveAttribute("aria-invalid", "true");
  expect(control("bind-confirm")).toBeDisabled();
  await enterToken();
  change("hbase-flags-token", "b".repeat(64));
  await waitFor(() => expect(control("format")).toHaveTextContent("does not match"));
  expect(control("bind-confirm")).not.toBeChecked();
  expect(control("bind-confirm")).toBeDisabled();
  expect(control("bind")).toBeDisabled();
  expect(calls("bindHbaseFlagsReader")).toHaveLength(0);
});

it("saves only the service token and requires a fresh review before the first read", async () => {
  await enroll();
  await enterToken();
  const field = control("token");
  fireEvent.keyDown(field, { key: "Enter", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(field, { key: "Enter", repeat: true });
  expect(calls("bindHbaseFlagsReader")).toHaveLength(0);
  fireEvent.keyDown(field, { key: "Enter" });
  await screen.findByTestId("fleet-hbase-flags-saved");
  expect(field).toHaveValue("");
  expect(calls("bindHbaseFlagsReader")).toEqual([{ type: "bindHbaseFlagsReader", decision: {
    review: expect.any(String), targetRef: example.targetRef, flagsOwner: fleet.getState().subscriptionId,
    serviceId: example.hbaseFlags.serviceId, tokenSha256: example.hbaseFlags.tokenSha256,
    scopeSha256: example.scopeSha256, confirmed: true, serviceOnly: true, token: "a".repeat(64),
  } }]);
  expect(calls("start")).toHaveLength(0);
  expect(calls("bindHbaseReader")).toHaveLength(0);
  expect(JSON.stringify(fleet.getState())).not.toContain("a".repeat(64));
  await select();
  press("review");
  await screen.findByTestId("fleet-hbase-flags-role");
  expect(control("start")).toBeDisabled();
  authorize();
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access checks failed"));
  expect(calls("review")).toHaveLength(2);
  expect(calls("start")).toHaveLength(1);
  expect(JSON.stringify(calls("start"))).not.toContain("a".repeat(64));
});
it("clears a typed grant on Escape, replacement owner and Vault suspension", async () => {
  await enroll();
  for (const cause of ["escape", "owner", "vault"]) {
    await enterToken();
    const field = control("token");
    if (cause === "escape") {
      fireEvent.keyDown(field, { key: "Escape", isComposing: true, keyCode: 229 });
      expect(field).toHaveValue("a".repeat(64));
      fireEvent.keyDown(field, { key: "Escape" });
    } else {
      const previous = fleet.getState();
      const locked = vault.getState();
      act(() => {
        if (cause === "owner") fleet.setState({ subscriptionId: "replacement" });
        else vault.setState({ transitionPending: true });
        fleet.setState(previous, true);
        vault.setState(locked, true);
      });
    }
    await waitFor(() => expect(absent("token")).toBeNull());
    expect(field).toHaveValue("");
    await waitFor(() => expect(control("list")).toBeEnabled());
    await select();
    press("review");
    await screen.findByTestId("fleet-hbase-flags-token");
    expect(control("token")).toHaveValue("");
    expect(control("bind-confirm")).not.toBeChecked();
  }
  expect(calls("bindHbaseFlagsReader")).toHaveLength(0);
});

it("does not retry a lost binding receipt and recovers by a separate review", async () => {
  await enroll("Setup=1&hbSetBindLost");
  await enterToken();
  press("bind");
  await waitFor(() => expect(control("notice")).toHaveTextContent("decision could not be confirmed"));
  expect(absent("token")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  await select();
  press("review");
  await screen.findByTestId("fleet-hbase-flags-role");
  expect(calls("bindHbaseFlagsReader")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  expect(control("start")).toBeDisabled();
});
