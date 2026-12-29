import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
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
const get = (name: string) => screen.getByTestId("fleet-device-" + name);
const click = (name: string) => fireEvent.click(get(name));
const fill = (name: string, value: string) => fireEvent.change(get(name), { target: { value } });
const calls = (): DeviceRequest[] => invoke.mock.calls.filter(([name]) => name === endpoint)
  .map(([, args]) => args.request.command as MailCommand)
  .flatMap((command) => command.type === "deviceCalendar" ? [command.request] : []);
const actions = () => calls().map((request) => request.type === "confirm" ? request.mode : request.type);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
const cancel = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
const dialog = () => screen.findByTestId("confirm-dialog-message");
const status = () => screen.findByTestId("fleet-device-result");
const fixture = "/?fleetFixture=personal-mail&deviceCalendar=1";

beforeEach(() => {
  window.history.replaceState({}, "", fixture);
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

async function selectAccount() {
  const selection = await screen.findByTestId("fleet-personal-account") as HTMLSelectElement;
  expect(screen.queryByTestId("fleet-personal-device")).toBeNull();
  fireEvent.change(selection, { target: { value: selection.options[1].value } });
}
async function enter(pending = false) {
  await selectAccount();
  expect(screen.getByTestId("fleet-personal-draft")).toBeEnabled();
  expect(screen.getByTestId("fleet-personal-action")).not.toHaveTextContent("Upcoming calendar events");
  fireEvent.click(screen.getByTestId("fleet-personal-device"));
  await screen.findByTestId(pending ? "fleet-device-recover" : "fleet-device-list");
}
async function open(extra = "") {
  window.history.replaceState({}, "", fixture + extra);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const opener = await screen.findByTestId("fleet-personal-open");
  opener.focus();
  fireEvent.click(opener);
  await enter();
}
async function create() {
  click("new");
  fill("title", "Team time");
  click("review");
  await confirm();
  return status();
}
async function read() {
  click("list");
  expect(await dialog()).toHaveTextContent("including past entries");
  await confirm();
  return screen.findByTestId("fleet-device-book");
}
async function selectEntry() {
  const choice = await screen.findByTestId("fleet-device-choice") as HTMLSelectElement;
  expect(choice).toHaveFocus();
  expect(choice.options[1].text).toBe("1 · Team time");
  fill("choice", choice.options[1].value);
}

it("keeps signed Mail 0.1.61 usable and ignores an injected capability on a replica or without the signed command", async () => {
  const settings = { maxConcurrentSlots: 3, activeSlots: 0, personalMail: true, personalCalendar: true };
  const key = "personal.calendar";
  expect(localCapabilities([key], "other", settings)).not.toContain(key);
  expect(localCapabilities([key], "main", { ...settings, personalMail: false })).not.toContain(key);
  expect(localCapabilities([key], "main", { ...settings, personalCalendar: false })).not.toContain(key);
  expect(localCapabilities([key], "main", settings).filter((s) => s === key)).toHaveLength(1);
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-personal-open"));
  await selectAccount();
  expect(screen.queryByTestId("fleet-personal-device")).toBeNull();
  expect(screen.getByTestId("fleet-personal-action")).toHaveTextContent("Upcoming calendar events");
  expect(screen.getByTestId("fleet-personal-draft")).toBeEnabled();
  expect(calls()).toEqual([]);
});

it("requires an exact date, fixed offset and title before preview and keeps rejected edits private", async () => {
  await open();
  expect(get("account")).toHaveTextContent("Local sample");
  expect(get("account")).toHaveTextContent("0.1.62");
  expect(get("scope")).toHaveTextContent("No CalDAV sync");
  expect(get("backup")).toHaveTextContent("excludes this calendar from backups and restores");
  click("new");
  expect(get("title")).toHaveFocus();
  click("review");
  expect(get("invalid")).toHaveTextContent("required title");
  expect(get("title")).toHaveAttribute("aria-invalid", "true");
  fill("title", "Meeting");
  const initial = (get("start") as HTMLInputElement).value;
  fill("start", "2031-02-29 16:00");
  click("review");
  expect(get("start")).toHaveFocus();
  fill("start", initial);
  fill("offset", "-00:00");
  click("review");
  expect(get("offset")).toHaveFocus();
  fill("offset", "-12:00");
  fill("duration", "45");
  for (const keys of [{ isComposing: true }, { keyCode: 229 }, { shiftKey: true }, { repeat: true }]) {
    fireEvent.keyDown(get("title"), { key: "Enter", ...keys });
  }
  expect(actions()).toEqual(["status"]);
  fireEvent.keyDown(get("title"), { key: "Enter" });
  const message = await dialog();
  for (const hint of ["Local sample", "Meeting", initial, "UTC-12:00", "excludes this calendar", "No CalDAV sync"]) {
    expect(message).toHaveTextContent(hint);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(get("title")).toBeDisabled();
  await cancel();
  await screen.findByTestId("fleet-device-declined");
  expect(get("title")).toHaveValue("Meeting");
  expect(get("review")).toHaveFocus();
  fill("title", "Team time");
  click("review");
  expect(await dialog()).toHaveTextContent("Team time");
  await confirm();
  expect(await status()).toHaveTextContent("Created one local appointment");
  expect(screen.queryByTestId("fleet-device-title")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("Team time");
  expect(actions()).toEqual(["status", "review", "dismiss", "review", "create"]);
  expect(calls().at(-1)).toEqual({ type: "confirm", review: expect.any(String), mode: "create", confirmed: true });
});

it("opens an independently approved listing and binds a cancelled then confirmed deletion to the same entry", async () => {
  await open();
  await create();
  click("again");
  await enter();
  await read();
  expect(screen.queryByTestId("fleet-device-remove")).toBeNull();
  await selectEntry();
  expect(get("detail")).toHaveTextContent("Team time");
  click("remove");
  expect(await dialog()).toHaveTextContent("cannot be recovered");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await cancel();
  await screen.findByTestId("fleet-device-declined");
  expect(get("remove")).toHaveFocus();
  expect(get("detail")).toHaveTextContent("Team time");
  click("remove");
  await confirm();
  expect(await status()).toHaveTextContent("Deleted the selected local appointment");
  expect(screen.queryByTestId("fleet-device-detail")).toBeNull();
  const pair = calls().filter((request) => request.type === "reviewRemoval");
  expect(pair).toHaveLength(2);
  expect(pair[0]).toEqual(pair[1]);
  expect(actions().filter((s) => s === "remove")).toHaveLength(1);
  click("again");
  await enter();
  expect(await read()).toHaveTextContent("No local appointments");
});

it("recovers a lost creation receipt without an automatic second change and without exposing the title", async () => {
  await open("&deviceLoss=create");
  expect(await create()).toHaveTextContent("could not be verified");
  click("again");
  await enter(true);
  expect(get("pending")).toHaveTextContent("previous creation");
  expect(screen.queryByTestId("fleet-device-new")).toBeNull();
  expect(screen.queryByTestId("fleet-device-list")).toBeNull();
  click("recover");
  expect(await dialog()).toHaveTextContent("Read the original appointment twice");
  expect(await dialog()).not.toHaveTextContent("Team time");
  await confirm();
  expect(await status()).toHaveTextContent("matches the reviewed details");
  expect(actions().filter((s) => s === "create")).toHaveLength(1);
  expect(actions().filter((s) => s === "recover")).toHaveLength(1);
});

it("keeps a lost deletion distinct from a claim that creation never happened", async () => {
  await open("&deviceLoss=remove");
  await create();
  click("again");
  await enter();
  await read();
  await selectEntry();
  click("remove");
  await confirm();
  expect(await status()).toHaveTextContent("could not be verified");
  click("again");
  await enter(true);
  expect(get("pending")).toHaveTextContent("previous deletion");
  click("recover");
  await confirm();
  expect(await status()).toHaveTextContent("absent now");
  expect(get("result")).toHaveTextContent("does not establish what happened earlier");
  expect(actions().filter((s) => s === "remove")).toHaveLength(1);
});

it("returns focus after declining discard and wipes a calendar decision on a Vault transition", async () => {
  await open();
  click("new");
  fill("title", "Team time");
  fireEvent.keyDown(get("title"), { key: "Escape" });
  expect(await dialog()).toHaveTextContent("unsaved title and time");
  await cancel();
  await waitFor(() => expect(get("title")).toHaveFocus());
  click("review");
  await dialog();
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(screen.queryByTestId("fleet-device-modal")).toBeNull();
  expect(actions()).not.toContain("create");
});

it("shows translated storage limits and clears a pending selection on module replacement", async () => {
  await open();
  act(() => setLocale("zh-CN"));
  expect(get("scope")).toHaveTextContent("无 CalDAV 同步");
  expect(get("backup")).toHaveTextContent("旧版应用可能会将它纳入备份");
  click("new");
  fill("title", "散步");
  click("review");
  expect(await dialog()).toHaveTextContent("散步");
  act(() => signalPluginRegistryChanged("mail"));
  await waitFor(() => expect(screen.queryByTestId("fleet-device-modal")).toBeNull());
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(actions()).not.toContain("create");
});

it("keeps each list page bounded and clears the selected token on both page changes", async () => {
  await open("&devicePage=1");
  await read();
  const choice = get("choice") as HTMLSelectElement;
  expect(choice.options).toHaveLength(9);
  expect(get("page")).toHaveTextContent("1–8 of 9");
  expect(get("back")).toBeDisabled();
  fill("choice", choice.options[1].value);
  expect(get("detail")).toHaveTextContent("Sample 1");
  click("next");
  expect(choice).toHaveFocus();
  expect(choice).toHaveValue("");
  expect(get("next")).toBeDisabled();
  expect(get("page")).toHaveTextContent("9–9 of 9");
  expect(screen.queryByTestId("fleet-device-detail")).toBeNull();
  expect(screen.queryByTestId("fleet-device-remove")).toBeNull();
  fill("choice", choice.options[1].value);
  expect(get("detail")).toHaveTextContent("Sample 9");
  click("back");
  expect(choice).toHaveValue("");
  expect(screen.queryByTestId("fleet-device-remove")).toBeNull();
});

it("does not publish a late committed response after the original account context closes", async () => {
  await open();
  click("new");
  fill("title", "Private meeting");
  click("review");
  await dialog();
  let respond!: (value: unknown) => void;
  const pending = new Promise<unknown>((done) => { respond = done; });
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd, args) => args?.request?.command?.request?.type === "confirm" ? pending : original(cmd, args));
  await confirm();
  await waitFor(() => expect(actions()).toContain("create"));
  click("close");
  expect(await status()).toHaveTextContent("could not be verified");
  expect(screen.queryByTestId("fleet-device-title")).toBeNull();
  await act(async () => respond({ status: "created", title: "Private meeting" }));
  expect(get("result")).toHaveTextContent("could not be verified");
  expect(get("result")).not.toHaveTextContent("Private meeting");
  expect(actions().filter((s) => s === "create")).toHaveLength(1);
});
