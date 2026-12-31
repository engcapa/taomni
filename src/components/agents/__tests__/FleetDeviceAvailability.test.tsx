import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import type { DeviceRequest, MailCommand } from "../../../lib/orchestration/personalMail";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const endpoint = "orchestration_personal_mail";
const url = window.location.href;
const locale = getLocale();
const get = (id: string) => screen.getByTestId("fleet-availability-" + id);
const click = (id: string) => fireEvent.click(get(id));
const fill = (id: string, value: string) => fireEvent.change(get(id), { target: { value } });
const absent = (id: string) => expect(screen.queryByTestId("fleet-availability-" + id)).toBeNull();
const commands = (): MailCommand[] => invoke.mock.calls.filter(([name]) => name === endpoint)
  .map(([, args]) => args.request.command as MailCommand);
const devices = (): DeviceRequest[] => commands().flatMap((cmd) => cmd.type === "deviceCalendar" ? [cmd.request] : []);
const actions = () => devices().map((v) => v.type);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
const message = () => screen.findByTestId("confirm-dialog-message");
const result = () => screen.findByTestId("fleet-availability-result");
const failure = () => screen.findByTestId("fleet-device-result");

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vault.setState(vault.getInitialState(), true);
});

async function account() {
  const select = await screen.findByTestId("fleet-personal-account") as HTMLSelectElement;
  expect(screen.queryByTestId("fleet-personal-device")).toBeNull();
  fireEvent.change(select, { target: { value: select.options[1].value } });
  fireEvent.click(screen.getByTestId("fleet-personal-device"));
}

async function open(sample = "sample") {
  const extra = sample ? "&availability=" + sample : "";
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail&deviceCalendar=1" + extra);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-personal-open"));
  await account();
  await screen.findByTestId("fleet-device-list");
}

async function edit(sample = "sample") {
  await open(sample);
  click("open");
  await screen.findByTestId("fleet-availability-date");
  fill("offset", "+05:45");
  click("today");
  fill("days", "3");
  fill("from", "08:00");
  fill("until", "17:00");
}

it("keeps device appointments accessible on Mail 0.1.62 with an explicit upgrade hint", async () => {
  await open("");
  expect(get("upgrade")).toHaveTextContent("Mail 0.1.63");
  absent("open");
  expect(screen.getByTestId("fleet-device-new")).toBeEnabled();
  expect(screen.getByTestId("fleet-device-list")).toBeEnabled();
  expect(actions()).toEqual(["status"]);
});

it("requires real local dates and fixed offsets before making any availability request", async () => {
  await edit();
  expect(get("guide")).toHaveTextContent("daylight saving");
  expect(get("scope")).toHaveTextContent("without titles");
  for (const [key, bad, good] of [
    ["date", "2031-02-29", ""], ["offset", "-00:00", "+05:45"],
    ["from", "24:00", "08:00"], ["until", "08:00", "17:00"],
  ]) {
    fill(key, bad);
    click("review");
    expect(get(key)).toHaveFocus();
    expect(get(key)).toHaveAttribute("aria-invalid", "true");
    expect(get(key)).toHaveAttribute("aria-describedby", get("invalid").id);
    if (good) fill(key, good);
    else click("today");
    absent("invalid");
  }
  for (const modifier of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { altKey: true }, { shiftKey: true }]) {
    fireEvent.keyDown(get("from"), { key: "Enter", ...modifier });
  }
  expect(actions()).toEqual(["status"]);
  click("back");
  await waitFor(() => expect(screen.getByTestId("fleet-device-list")).toHaveFocus());
  expect(get("open")).toBeEnabled();
});

it("keeps a declined review editable and issues a separately confirmed daily snapshot with no event details", async () => {
  await edit();
  fireEvent.keyDown(get("until"), { key: "Enter" });
  const prompt = await message();
  for (const part of ["Local sample", "Mail 0.1.63", "08:00", "17:00", "UTC+05:45", "Overlapping appointments count once"]) {
    expect(prompt).toHaveTextContent(part);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(get("from")).toBeDisabled();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-availability-declined")).toHaveTextContent("No minutes were read");
  expect(get("days")).toHaveValue("3");
  await waitFor(() => expect(get("review")).toHaveFocus());
  expect(actions()).toEqual(["status", "review", "dismiss"]);
  fill("from", "09:00");
  click("review");
  expect(await message()).toHaveTextContent("09:00");
  await confirm();
  const shown = await result();
  expect(shown).toHaveTextContent("90 busy · 390 free");
  expect(shown).toHaveTextContent("0 busy · 480 free");
  expect(shown).toHaveTextContent("15 busy · 465 free");
  expect(shown).toHaveTextContent("split across the day");
  expect(shown.querySelectorAll("dt")).toHaveLength(3);
  expect(shown).not.toHaveTextContent("Local sample");
  expect(screen.queryByTestId("fleet-device-remove")).toBeNull();
  absent("review");
  expect(actions()).toEqual(["status", "review", "dismiss", "review", "confirmAvailability"]);
  const requests = devices();
  const dismiss = requests[2];
  const read = requests[4];
  if (dismiss.type !== "dismiss" || read.type !== "confirmAvailability") throw new Error("Wrong calendar action");
  expect(read.review).not.toBe(dismiss.review);
  expect(read.window).toMatchObject({ days: 3, offsetMinutes: 345, fromMinute: 540, untilMinute: 1020 });
  expect(JSON.stringify(requests)).not.toContain("title");
  expect(JSON.stringify(requests)).not.toContain("eventRef");
  click("again");
  await screen.findByTestId("fleet-personal-account");
  absent("result");
  expect(screen.queryByTestId("fleet-personal-device")).toBeNull();
});

it("uses Chinese scope, confirmation, actual daily units and cancellation labels", async () => {
  await edit();
  act(() => setLocale("zh-CN"));
  expect(get("scope")).toHaveTextContent("每天只显示分钟数");
  expect(get("back")).toHaveTextContent("返回日历");
  click("review");
  expect(await message()).toHaveTextContent("重叠日程只计算一次");
  await confirm();
  expect(await result()).toHaveTextContent("占用 90 分钟 · 空闲 450 分钟");
  expect(get("result")).toHaveTextContent("空闲时间可能不连续");
});

it("rejects all days on final-day drift and requires a new account choice before retry", async () => {
  await edit("drift");
  click("review");
  await confirm();
  expect(await failure()).toHaveTextContent("No verified totals");
  absent("result");
  absent("open");
  expect(actions()).toEqual(["status", "review", "confirmAvailability"]);
  fireEvent.click(screen.getByTestId("fleet-device-again"));
  await screen.findByTestId("fleet-personal-account");
  expect(commands().some((cmd) => cmd.type === "clear")).toBe(true);
});

it("checks the account and host again before displaying a successful read", async () => {
  await edit("lost");
  click("review");
  await confirm();
  expect(await failure()).toHaveTextContent("No verified totals");
  absent("result");
  expect(actions()).toEqual(["status", "review", "confirmAvailability"]);
  expect(commands().filter((v) => v.type === "check").length).toBeGreaterThanOrEqual(2);
});

it("revokes an unsubmitted approval on a replacement subscription even when the generation matches", async () => {
  await edit();
  click("review");
  await message();
  act(() => fleet.setState({ subscriptionId: crypto.randomUUID() }));
  expect(await failure()).toHaveTextContent("No verified totals");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(actions()).toEqual(["status", "review"]);
  absent("result");
});

it("conceals a completed report across a refresh and rechecks the original context without resubmitting", async () => {
  await edit();
  click("review");
  await confirm();
  await result();
  const original = invoke.getMockImplementation()!;
  let resume!: () => void;
  const hold = new Promise<void>((done) => { resume = done; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === endpoint && args?.request?.command?.type === "check") await hold;
    return original(cmd, args);
  });
  const before = commands().length;
  act(() => fleet.setState({ subscriptionId: crypto.randomUUID() }));
  expect(await screen.findByTestId("fleet-availability-progress")).toHaveTextContent("Checking access");
  absent("result");
  await waitFor(() => expect(commands().length).toBeGreaterThan(before));
  await act(async () => { resume(); });
  expect(await result()).toHaveTextContent("90 busy");
  expect(actions().filter((v) => v === "confirmAvailability")).toHaveLength(1);
  const contexts = invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.context);
  expect(new Set(contexts).size).toBe(1);
});

it("wipes the reading when the original module is replaced", async () => {
  await edit();
  click("review");
  await confirm();
  await result();
  act(() => signalPluginRegistryChanged("mail"));
  await waitFor(() => expect(screen.queryByTestId("fleet-device-modal")).toBeNull());
  absent("result");
  expect(commands().some((v) => v.type === "clear")).toBe(true);
});

it("clears late reads on a Vault transition and never translates cancellation into availability", async () => {
  await edit();
  click("review");
  await message();
  let release!: () => void;
  const hold = new Promise<void>((resolve) => { release = resolve; });
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd, args) => {
    const response = await original(cmd, args);
    if (args?.request?.command?.request?.type === "confirmAvailability") await hold;
    return response;
  });
  await confirm();
  await waitFor(() => expect(actions()).toContain("confirmAvailability"));
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(screen.queryByTestId("fleet-device-modal")).toBeNull());
  await act(async () => { release(); });
  absent("result");
  expect(actions().filter((v) => v === "confirmAvailability")).toHaveLength(1);
  expect(commands().some((v) => v.type === "clear")).toBe(true);
});

it("blocks the new action while an older creation is awaiting independent reconciliation", async () => {
  await open("sample&deviceLoss=create");
  fireEvent.click(screen.getByTestId("fleet-device-new"));
  fireEvent.change(screen.getByTestId("fleet-device-title"), { target: { value: "Unconfirmed" } });
  fireEvent.click(screen.getByTestId("fleet-device-review"));
  await confirm();
  expect(await failure()).toHaveTextContent("could not be verified");
  fireEvent.click(screen.getByTestId("fleet-device-again"));
  await account();
  await screen.findByTestId("fleet-device-recover");
  absent("open");
  expect(actions()).not.toContain("confirmAvailability");
});

it("does not send a confirmation that arrives after the displayed review deadline", async () => {
  await edit();
  click("review");
  await message();
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(Date.now() + 61000);
  await confirm();
  expect(await failure()).toHaveTextContent("No verified totals");
  expect(actions()).toEqual(["status", "review"]);
  absent("result");
});

it("keeps a report concealed if ownership changes twice before the original context check resolves", async () => {
  await edit();
  click("review");
  await confirm();
  await result();
  const original = invoke.getMockImplementation()!;
  let resume!: () => void;
  const pending = new Promise<void>((done) => { resume = done; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === endpoint && args?.request?.command?.type === "check") await pending;
    return original(cmd, args);
  });
  const initial = fleet.getState().subscriptionId;
  const count = commands().filter((cmd) => cmd.type === "check").length;
  act(() => fleet.setState({ subscriptionId: crypto.randomUUID() }));
  await waitFor(() => expect(commands().filter((cmd) => cmd.type === "check").length).toBeGreaterThan(count));
  absent("result");
  act(() => fleet.setState({ subscriptionId: initial }));
  absent("result");
  await act(async () => { resume(); });
  expect(await failure()).toHaveTextContent("No verified totals");
  absent("result");
  expect(actions()).toEqual(["status", "review", "confirmAvailability"]);
});
