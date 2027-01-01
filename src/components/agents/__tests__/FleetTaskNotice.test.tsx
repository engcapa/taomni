import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { saveStubVault, VAULT_STORAGE_KEY } from "../../../stubs/commands/vault";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const initialLocale = getLocale();
const initialUrl = window.location.href;
const initialVault = localStorage.getItem(VAULT_STORAGE_KEY);
const prefix = "fleet-notice-";
const get = (name: string) => screen.getByTestId(prefix + name);
const present = (name: string) => screen.queryByTestId(prefix + name);
const click = (name: string) => fireEvent.click(get(name));
const ready = (name: string) => waitFor(() => expect(get(name)).toBeEnabled());
const result = (text: string) => waitFor(() => expect(get("result")).toHaveTextContent(text));
const select = (value: string) => fireEvent.change(get("language"), { target: { value } });
const task = (n: number) => fireEvent.click(screen.getByTestId("fleet-task-item-T-" + n));
const commands = (step?: string) => invoke.mock.calls.filter(([name, args]) => name === "orchestration_local_notice"
  && (!step || args.request.command.type === step)).map(([, args]) => args.request);

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  saveStubVault({ state: "unlocked", entries: [] });
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  if (initialVault === null) localStorage.removeItem(VAULT_STORAGE_KEY);
  else localStorage.setItem(VAULT_STORAGE_KEY, initialVault);
  setLocale(initialLocale);
  window.history.replaceState({}, "", initialUrl);
});

async function open(mode = "") {
  window.history.replaceState({}, "", "/?fleetFixture=task-notice&outcome=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await ready("check");
}

async function check() {
  click("check");
  await ready("language");
  expect(get("language")).toHaveValue("");
  expect(get("review")).toBeDisabled();
}

async function preview(language = "en") {
  await check();
  select(language);
  click("review");
  await ready("cancel");
  expect(get("submit")).toBeDisabled();
  expect(get("confirm")).not.toBeChecked();
}

function submit() {
  click("confirm");
  expect(get("submit")).toBeEnabled();
  click("submit");
}

function pause(step: string) {
  let resume!: () => void;
  const barrier = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration(cmd, args);
    if (cmd === "orchestration_local_notice" && args.request.command.type === step) await barrier;
    return value;
  });
  return async () => {
    await act(async () => { resume(); await barrier; });
  };
}

it("starts without reading status or probing a service and scopes the check to the selected terminal task", async () => {
  await open();
  expect(commands()).toEqual([]);
  expect(present("language")).toBeNull();
  await check();
  expect(get("language")).toHaveFocus();
  expect(get("target")).toHaveTextContent("Attempt 1 completed");
  expect(get("caution")).toHaveTextContent("lock screen");
  expect(commands().map((r) => r.command)).toEqual([{ type: "status" }]);
  task(143);
  expect(screen.queryByTestId("fleet-notice")).toBeNull();
  task(142);
  await check();
  expect(get("target")).toHaveTextContent("Attempt 1 failed");
  expect(commands("status")[1].binding.target.taskId).toBe("T-142");
});

it("restores focus on cancellation and requires new language and consent on the next review", async () => {
  await open();
  await preview("zh-CN");
  expect(get("cancel")).toHaveFocus();
  expect(get("title")).toHaveTextContent("Taomni");
  expect(get("body")).toHaveTextContent("一项任务已完成。");
  click("confirm");
  click("cancel");
  await result("Review cancelled");
  expect(get("check")).toHaveFocus();
  expect(commands("submit")).toHaveLength(0);
  await preview();
  expect(get("body")).toHaveTextContent("A task completed.");
  expect(commands("review")).toHaveLength(2);
  expect(commands("cancel")).toHaveLength(1);
});

it("displays the exact limited receipt and sends one fixed submission without task content", async () => {
  await open();
  await preview();
  expect(present("check")).toBeNull();
  click("confirm");
  click("confirm");
  expect(get("submit")).toBeDisabled();
  submit();
  await result("The desktop service accepted the request");
  expect(get("result")).toHaveTextContent("Display and delivery are unconfirmed");
  expect(get("check")).toHaveFocus();
  expect(get("record")).toHaveTextContent("Taomni · A task completed.");
  expect(present("submit")).toBeNull();
  expect(commands().map((r) => r.command.type)).toEqual(["status", "review", "submit"]);
  const sent = commands("submit")[0];
  expect(sent.binding).toEqual(commands("status")[0].binding);
  expect(sent.command).toEqual({ type: "submit", confirmed: true, review: expect.any(String), language: "en" });
  for (const secret of ["duplicate payment", "disp-141", "private", "task/fix", "A task", "Taomni", "workspace"]) {
    expect(JSON.stringify(sent)).not.toContain(secret);
  }
  click("check");
  await ready("check");
  expect(commands("submit")).toHaveLength(1);
  expect(present("review")).toBeNull();
});

it("keeps failure notifications and Chinese UI scoped to the selected attempt", async () => {
  await open("rejected");
  task(142);
  await preview("zh-CN");
  act(() => setLocale("zh-CN"));
  expect(get("body")).toHaveTextContent("一项任务失败。");
  expect(get("submit")).toHaveTextContent("提交一次");
  submit();
  await result("服务拒绝了请求");
  expect(get("result")).toHaveTextContent("本次执行不能再次提交");
  expect(commands("submit")[0].binding.target.state).toBe("failed");
  task(141);
  await check();
  expect(get("result")).toHaveTextContent("本次执行还没有提交记录");
});

it("prevents repeat requests after an unknown outcome even when the original task is reopened", async () => {
  await open("unknown");
  await preview();
  submit();
  await result("The outcome is unknown");
  task(142);
  task(141);
  click("check");
  await result("The outcome is unknown");
  expect(present("language")).toBeNull();
  expect(commands("submit")).toHaveLength(1);
});

it("reads back a lost reply with a status request and never resubmits the approval", async () => {
  await open("lost");
  await preview();
  submit();
  await result("No verified reply");
  expect(present("record")).toBeNull();
  expect(present("submit")).toBeNull();
  click("check");
  await result("The desktop service accepted the request");
  expect(commands().map((r) => r.command.type)).toEqual(["status", "review", "submit", "status"]);
});

it("does not present a forged delivery flag as a success", async () => {
  await open("forged");
  await preview();
  submit();
  await result("No verified reply");
  expect(present("record")).toBeNull();
  expect(present("submit")).toBeNull();
  expect(get("result")).not.toHaveTextContent("accepted");
});

it("shows the durable rate limit without offering a review or any send control", async () => {
  await open("limited");
  click("check");
  await result("three attempts per minute");
  expect(present("language")).toBeNull();
  expect(present("submit")).toBeNull();
  expect(commands("review")).toHaveLength(0);
});

it("returns to the local check if no authenticated session daemon is available", async () => {
  await open("unavailable");
  await check();
  select("en");
  click("review");
  await result("service could not be verified");
  expect(get("check")).toHaveFocus();
  expect(present("confirm")).toBeNull();
  expect(commands("submit")).toHaveLength(0);
});

it("rejects a substituted reviewer context before disclosing any preview", async () => {
  await open("changed");
  await check();
  select("en");
  click("review");
  await result("Could not verify");
  expect(present("body")).toBeNull();
  expect(present("confirm")).toBeNull();
  expect(commands("submit")).toHaveLength(0);
});

it("drops an outstanding review on task switch and cancels the original ticket even when it arrives late", async () => {
  await open();
  const finish = pause("review");
  await check();
  select("en");
  click("review");
  expect(get("review")).toBeDisabled();
  task(142);
  await finish();
  await waitFor(() => expect(commands("cancel")).toHaveLength(1));
  expect(commands("cancel")[0].binding).toEqual(commands("review")[0].binding);
  expect(commands("cancel")[0].binding.target.taskId).toBe("T-141");
  expect(present("confirm")).toBeNull();
  await check();
  expect(get("target")).toHaveTextContent("Attempt 1 failed");
});

it("disables duplicate confirmation and never copies an old receipt into another task", async () => {
  await open();
  await preview();
  const finish = pause("submit");
  submit();
  expect(get("submit")).toBeDisabled();
  expect(get("confirm")).toBeDisabled();
  expect(get("cancel")).toBeDisabled();
  click("submit");
  expect(commands("submit")).toHaveLength(1);
  task(142);
  await finish();
  expect(present("record")).toBeNull();
  expect(commands("cancel")).toHaveLength(0);
  task(141);
  click("check");
  await result("accepted the request");
  expect(commands("submit")).toHaveLength(1);
});

it("abandons the checked ticket on Vault lock and requires an independent check after unlock", async () => {
  await open();
  await preview();
  click("confirm");
  act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(screen.queryByTestId("fleet-notice")).toBeNull();
  expect(commands("cancel")).toHaveLength(1);
  act(() => vault.setState({ state: "unlocked", securityEpoch: vault.getState().securityEpoch + 1 }));
  await ready("check");
  expect(commands("status")).toHaveLength(1);
  expect(commands("review")).toHaveLength(1);
  expect(present("confirm")).toBeNull();
  await preview();
  expect(commands("review")[0].binding.context).not.toBe(commands("review")[1].binding.context);
  expect(commands("submit")).toHaveLength(0);
});

it("withdraws review on loss of visibility without automatically opening the service again", async () => {
  await open();
  await preview();
  click("confirm");
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  hidden.mockReturnValue(false);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  await result("Review closed");
  expect(commands("cancel")).toHaveLength(1);
  expect(commands("submit")).toHaveLength(0);
  expect(present("confirm")).toBeNull();
});

it("does not accept consent after the review deadline even if a suspended timer has not run", async () => {
  await open();
  await preview();
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 31000);
  submit();
  await result("Review expired");
  expect(commands("cancel")).toHaveLength(1);
  expect(commands("submit")).toHaveLength(0);
});

it("requires current capability subscription task revision run state and an unambiguous original task", async () => {
  await open();
  await preview();
  const initial = fleet.getState();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(present("confirm")).toBeNull();
  expect(commands("cancel")).toHaveLength(1);
  act(() => fleet.setState({ subscriptionId: initial.subscriptionId }));
  await preview();
  act(() => fleet.setState({ tasks: initial.tasks.map((row) =>
    row.id === "T-141" ? { ...row, revision: "5" } : row) }));
  expect(present("confirm")).toBeNull();
  act(() => fleet.setState({ tasks: initial.tasks, capabilities: [] }));
  expect(screen.queryByTestId("fleet-notice")).toBeNull();
  act(() => fleet.setState({ capabilities: initial.capabilities, windowLabel: "other" }));
  expect(screen.queryByTestId("fleet-notice")).toBeNull();
  act(() => fleet.setState({ windowLabel: "main", runs: initial.runs.map((row) => ({ ...row, state: "frozen" as const })) }));
  expect(screen.queryByTestId("fleet-notice")).toBeNull();
  expect(commands("submit")).toHaveLength(0);
});

it("respects IME and native select handling and consumes only an unmodified Escape during review", async () => {
  await open();
  await check();
  fireEvent.keyDown(get("language"), { key: "Escape" });
  select("en");
  click("review");
  await ready("cancel");
  for (const event of [{ keyCode: 229 }, { isComposing: true }, { repeat: true }, { shiftKey: true }]) {
    fireEvent.keyDown(get("cancel"), { key: "Escape", ...event });
  }
  expect(commands("cancel")).toHaveLength(0);
  fireEvent.keyDown(get("confirm"), { key: "Escape" });
  await result("Review cancelled");
  expect(commands("cancel")).toHaveLength(1);
  expect(commands("submit")).toHaveLength(0);
  expect(get("check")).toHaveFocus();
});

it.each(["capability", "subscription", "vault", "revision", "settings", "error"])(
  "retires notice consent on transient %s loss before React renders again", async (reason) => {
    await open();
    await preview();
    click("confirm");
    const button = get("submit");
    const state = fleet.getState();
    act(() => {
      if (reason === "vault") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      } else {
        const patch = reason === "capability" ? { capabilities: [] }
          : reason === "subscription" ? { subscriptionId: "other" }
          : reason === "settings" ? { settingsOpen: true }
          : reason === "error" ? { error: "not available" }
          : { tasks: state.tasks.map((row) => row.id === "T-141" ? { ...row, revision: "9" } : row) };
        fleet.setState(patch);
        fleet.setState(state);
      }
      button.click();
    });
    expect(commands("submit")).toHaveLength(0);
    expect(commands("cancel")).toHaveLength(1);
    expect(present("confirm")).toBeNull();
    await ready("check");
    await preview();
    expect(commands("review")[0].binding.context).not.toBe(commands("review")[1].binding.context);
  },
);

it("drops the late local notice receipt after transient authority loss and allows manual readback", async () => {
  await open();
  await preview();
  const finish = pause("submit");
  submit();
  const state = fleet.getState();
  act(() => {
    fleet.setState({ capabilities: [] });
    fleet.setState({ capabilities: state.capabilities });
  });
  await finish();
  await ready("check");
  expect(present("record")).toBeNull();
  expect(commands("cancel")).toHaveLength(0);
  click("check");
  await result("accepted the request");
  expect(commands("submit")).toHaveLength(1);
});

it("prevents a second review after a contradictory readback of an observed notice attempt", async () => {
  await open("recheck");
  await preview();
  submit();
  await result("accepted the request");
  click("check");
  await result("does not match the previous attempt");
  expect(present("record")).toBeNull();
  expect(present("language")).toBeNull();
  expect(present("review")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(get("result")).toHaveTextContent("与上次核实的尝试不符");
  click("check");
  await waitFor(() => expect(get("record")).toHaveTextContent("A task completed."));
  expect(commands("submit")).toHaveLength(1);
});
